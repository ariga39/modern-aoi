//! CPU-only reference decoder for trusted staged PgsvTd builds.
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Result},
    path::Path,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};

#[repr(C)]
struct Cell {
    width: u32,
    height: u32,
    frame: [u32; 2],
    pixels: *const u8,
    origin: [f32; 2],
}
type Proc = unsafe extern "system" fn() -> isize;
type Read = unsafe extern "system" fn(u32, *const u16, u32) -> usize;
type Address = unsafe extern "system" fn(u32, usize) -> *const Cell;
type Delete = unsafe extern "system" fn(u32, usize);
type Create = unsafe extern "system" fn(u32, u32, u32) -> usize;
type Combine = unsafe extern "system" fn(u32, usize, usize, u32) -> usize;

struct Synthesis {
    create: Create,
    address: Address,
    delete: Delete,
    combine: Combine,
}
impl Synthesis {
    fn load() -> Self {
        unsafe {
            let name: Vec<_> = "synthesis.dll\0".encode_utf16().collect();
            let dll = LoadLibraryW(name.as_ptr());
            assert!(!dll.is_null());
            Self {
                create: std::mem::transmute::<Proc, Create>(
                    GetProcAddress(dll, c"_PGSVTD_TCellCreate@12".as_ptr().cast()).unwrap(),
                ),
                address: std::mem::transmute::<Proc, Address>(
                    GetProcAddress(dll, c"_PGSVTD_TCellAddress@8".as_ptr().cast()).unwrap(),
                ),
                delete: std::mem::transmute::<Proc, Delete>(
                    GetProcAddress(dll, c"_PGSVTD_TCellDelete@8".as_ptr().cast()).unwrap(),
                ),
                combine: std::mem::transmute::<Proc, Combine>(
                    GetProcAddress(
                        dll,
                        c"_PGSVTD_TCellCnvtReferenceSynthesis@16".as_ptr().cast(),
                    )
                    .unwrap(),
                ),
            }
        }
    }
    fn verify(
        &self,
        img: &mut aoi_assets::agf::Raster,
        base: &aoi_assets::agf::Raster,
    ) -> Result<()> {
        if (img.width, img.height) != (base.width, base.height) {
            return Err(io::Error::other("Base size mismatch"));
        }
        unsafe {
            let stage = |data: &[u8]| {
                let h = (self.create)(0, img.width as u32, img.height as u32);
                assert_ne!(h, 0);
                let cell = (self.address)(0, h).as_ref().unwrap();
                assert!(!cell.pixels.is_null());
                std::ptr::copy_nonoverlapping(data.as_ptr(), cell.pixels.cast_mut(), data.len());
                h
            };
            let delta = stage(&img.bgra);
            let reference = stage(&base.bgra);
            let combined = (self.combine)(0, delta, reference, 1);
            assert_ne!(combined, 0);
            let native = (self.address)(0, combined).as_ref().unwrap();
            assert!(!native.pixels.is_null());
            assert_eq!(
                (native.width, native.height),
                (img.width as u32, img.height as u32)
            );
            let expected = std::slice::from_raw_parts(native.pixels, img.bgra.len());
            img.synthesize(base)?;
            let matched = expected == img.bgra;
            for h in [combined, reference, delta] {
                (self.delete)(0, h)
            }
            if !matched {
                return Err(io::Error::other("Reference synthesis mismatch"));
            }
        }
        Ok(())
    }
}

pub fn run() -> Result<()> {
    let game = std::env::args().nth(2).expect("expected game directory");
    let name: Vec<_> = "PgsvTd.dll\0".encode_utf16().collect();
    let dll = unsafe { LoadLibraryW(name.as_ptr()) };
    if dll.is_null() {
        return Err(io::Error::last_os_error());
    }
    let read: Read = unsafe {
        std::mem::transmute(
            GetProcAddress(dll, c"_PGSVTD_TCellFileRead@12".as_ptr().cast()).unwrap(),
        )
    };
    let address: Address = unsafe {
        std::mem::transmute(GetProcAddress(dll, c"_PGSVTD_TCellAddress@8".as_ptr().cast()).unwrap())
    };
    let delete: Delete = unsafe {
        std::mem::transmute(GetProcAddress(dll, c"_PGSVTD_TCellDelete@8".as_ptr().cast()).unwrap())
    };
    let sample: Vec<_> = "sample.agf\0".encode_utf16().collect();
    fs::File::create_new("sample.agf")?;
    let mut totals = BTreeMap::new();
    let mut index = 0;
    let mut synthesis = None;
    aoi_assets::agf::visit(Path::new(&game), |group, name, data, mut img, base| {
        fs::write("sample.agf", data)?;
        let handle = unsafe { read(0, sample.as_ptr(), 1) };
        if handle == 0 {
            return Err(io::Error::other(format!("read failed: {group}/{name}")));
        }
        // Null context selects a directly owned CPU cell. Address is borrowed until delete.
        let result = unsafe {
            let native = address(0, handle).as_ref().expect("missing cell");
            if native.width as usize != img.width
                || native.height as usize != img.height
                || native.frame.map(|v| v as usize) != img.frame
                || native.origin != img.origin
                || native.pixels.is_null()
            {
                Err(io::Error::other(format!(
                    "cell metadata mismatch: {group}/{name} {}x{} {:?} {:?}",
                    native.width, native.height, native.frame, native.origin
                )))
            } else {
                let bytes = std::slice::from_raw_parts(native.pixels, img.bgra.len());
                if bytes != img.bgra {
                    let pos = bytes
                        .iter()
                        .zip(&img.bgra)
                        .position(|(a, b)| a != b)
                        .unwrap()
                        & !3;
                    Err(io::Error::other(format!(
                        "pixel mismatch: {group}/{name} {} {:?} {:?}",
                        pos / 4,
                        &bytes[pos..pos + 4],
                        &img.bgra[pos..pos + 4]
                    )))
                } else {
                    Ok(())
                }
            }
        };
        unsafe { delete(0, handle) };
        result?;
        if let Some(base) = base {
            synthesis
                .get_or_insert_with(Synthesis::load)
                .verify(&mut img, base)?;
        }
        let count = totals
            .entry((group.to_owned(), img.version))
            .or_insert((0, 0u64, 0, 0));
        count.2 += usize::from(base.is_some());
        count.3 += usize::from(img.version == 2 && data[84] & 1 != 0);
        count.0 += 1;
        count.1 += (img.width * img.height) as u64;
        index += 1;
        if index == 1 || index % 500 == 0 {
            eprintln!("matched {index}: {group}/{name}")
        }
        Ok(())
    })?;
    fs::remove_file("sample.agf")?;
    let d3d: Vec<_> = "d3d9.dll\0".encode_utf16().collect();
    if !unsafe { GetModuleHandleW(d3d.as_ptr()) }.is_null() {
        return Err(io::Error::other("Unexpected D3D9 module"));
    }
    if index == 0 {
        return Err(io::Error::other("No AGF images"));
    }
    for ((group, version), (images, pixels, refs, tiles)) in totals {
        println!("{group}\t{version}\t{images}\t{pixels}\t{refs}\t{tiles}")
    }
    Ok(())
}
