//! Run only in the isolated fixture directory prepared by test.ps1.
#[cfg(not(all(windows, target_arch = "x86")))]
fn main() {
    panic!("the probe requires i686 Windows")
}
#[cfg(all(windows, target_arch = "x86"))]
mod agf;
#[cfg(all(windows, target_arch = "x86"))]
fn main() {
    if std::env::args().nth(1).as_deref() == Some("agf") {
        return agf::run().unwrap();
    }
    unsafe { x86::run() }
}

#[cfg(all(windows, target_arch = "x86"))]
#[path = "../../assets/tests/fixture/mod.rs"]
mod fixture;
#[cfg(all(windows, target_arch = "x86"))]
mod x86 {
    mod render;
    mod text;
    mod window;
    use aoi_assets::{decode, hd};
    use std::{ffi::CString, fs, mem::transmute};

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryA(name: *const u8) -> usize;
        fn GetModuleHandleA(name: *const u8) -> usize;
        fn GetProcAddress(module: usize, name: *const u8) -> usize;
    }
    type Cell = [u32; 10];
    fn ordinal(module: usize, n: usize) -> usize {
        let addr = unsafe { GetProcAddress(module, n as *const u8) };
        assert_ne!(addr, 0, "missing ordinal {n}");
        addr
    }

    // Keep the libraries
    // loaded until process exit and release each DLL-owned pixel buffer via ADM.
    pub unsafe fn run() {
        unsafe {
            window::isolate();
            std::env::set_var("MODERN_AOI_BACKEND", "d3d11");
            std::env::remove_var("MODERN_AOI_FULLSCREEN");
            let profile = std::env::var("MODERN_AOI_PROBE").unwrap_or_default();
            let old = profile == "sounan";
            let dll = if old {
                c".\\adm40.dll"
            } else {
                c".\\adm41.dll"
            };
            let proxy = LoadLibraryA(dll.as_ptr().cast());
            assert_ne!(proxy, 0, "{}", std::io::Error::last_os_error());
            let real = GetModuleHandleA(c"adm_backup.dll".as_ptr().cast());
            let ipf = GetModuleHandleA(c"ipf33.dll".as_ptr().cast());
            assert_ne!(real, 0);
            assert_ne!(ipf, 0);
            let names = include_str!("../../proxy/exports.txt");
            assert_eq!(names.lines().count(), 67);
            for (i, name) in names
                .lines()
                .chain(old.then_some("_ADM_DisplayScreen3@36"))
                .enumerate()
            {
                let n = i + 1;
                let symbol = CString::new(name).unwrap();
                let a = ordinal(proxy, n);
                let b = ordinal(real, n);
                assert_eq!(a, GetProcAddress(proxy, symbol.as_ptr().cast()), "{name}");
                assert_eq!(b, GetProcAddress(real, symbol.as_ptr().cast()), "{name}");
                assert_eq!(
                    a != b,
                    matches!(n, 3 | 4 | 8 | 10 | 14..=23 | 26 | 27 | 29..=31 | 37 | 39..=41 | 63 | 68),
                    "{name}"
                );
            }
            let count_addr = GetProcAddress(proxy, c"trace_count".as_ptr().cast());
            assert_ne!(count_addr, 0);
            let count: extern "C" fn(u32) -> u32 = transmute(count_addr);
            let create: extern "system" fn(&mut Cell, u32, u32) -> i32 =
                transmute(ordinal(proxy, 27));
            let delete: extern "system" fn(&mut Cell) = transmute(ordinal(proxy, 29));
            let dc: extern "system" fn(*const u32) -> u32 = transmute(ordinal(proxy, 23));
            let mut screen = [0u32; 30];
            let mut cell = [0; 10];
            for i in 1..=3 {
                screen[0x74 / 4] = 0x12340000 + i;
                assert_eq!(dc(screen.as_ptr()), screen[0x74 / 4]);
                assert_eq!(create(&mut cell, 7 + i, 3), 1);
                assert_eq!(cell[..3], [15, 7 + i, 3]);
                assert_ne!(cell[8], 0);
                delete(&mut cell);
                assert_eq!(cell, [0; 10]);
                assert_eq!((count(23), count(27)), (i, i));
            }
            println!(
                "x86: {} names and ordinals, 43 identical targets, GetDC/CreateCell x3 OK",
                67 + usize::from(old)
            );
            let bmp: extern "system" fn(*const u8, &mut Cell, u32) -> i32 =
                transmute(ordinal(ipf, 8));
            for bits in [1, 4, 8, 24] {
                let data = super::fixture::bitmap(bits);
                let img = decode(&data).unwrap();
                fs::write("sample.bmp", data).unwrap();
                assert_eq!(bmp(c"sample.bmp".as_ptr().cast(), &mut cell, 0), 1);
                assert_eq!(cell[..3], [15, 3, 2]);
                assert_ne!(cell[8], 0);
                assert_eq!(
                    std::slice::from_raw_parts(cell[8] as *const u16, 6),
                    img.pixels,
                    "{bits} bpp"
                );
                delete(&mut cell);
            }
            println!("1/4/8/24 bpp BMP fixtures match IPFDLL_ReadBMP");
            let read: extern "system" fn(*const u8, &mut Cell) -> i32 = transmute(ordinal(ipf, 6));
            let mut samples = Vec::new();

            let mut files = Vec::new();
            for arg in std::env::args_os().skip(1) {
                let path = std::path::PathBuf::from(arg);
                if path.is_dir() {
                    files.extend(hd::archives(&path).unwrap())
                } else {
                    files.push(path)
                }
            }
            for file in files {
                let bytes = fs::read(&file).unwrap();
                let entries = hd::images(&bytes).unwrap();
                if entries.is_empty() {
                    continue;
                }
                let mut total = 0;
                for (name, data) in &entries {
                    let img = decode(data).unwrap_or_else(|e| panic!("{name}: {e}"));
                    fs::write("sample.iph", data).unwrap();
                    let temp = c"sample.iph".as_ptr().cast();
                    let ok = if data.starts_with(b"BM") {
                        bmp(temp, &mut cell, 0)
                    } else {
                        read(temp, &mut cell)
                    };
                    assert_eq!(ok, 1, "{name}");
                    assert_eq!(
                        cell[..8],
                        [
                            15,
                            img.width as u32,
                            img.height as u32,
                            img.origin[0].into(),
                            img.origin[1].into(),
                            img.tile[0].into(),
                            img.tile[1].into(),
                            img.key.map(u32::from).unwrap_or(0x80000000)
                        ],
                        "{name}"
                    );
                    assert_eq!(cell[9], 0);
                    assert_ne!(cell[8], 0);
                    let pixels =
                        std::slice::from_raw_parts(cell[8] as *const u16, img.pixels.len());
                    if let Some(i) = pixels.iter().zip(&img.pixels).position(|(a, b)| a != b) {
                        panic!(
                            "{name} pixel {i}: {:04x} vs {:04x}",
                            pixels[i], img.pixels[i]
                        )
                    }
                    let archive = std::path::Path::new(&file)
                        .file_stem()
                        .and_then(|n| n.to_str());
                    if matches!(
                        (archive, name.as_str()),
                        (Some("ev"), "ev001a0.iph")
                            | (Some("st"), "ta01a00.iph")
                            | (Some("chip"), "buil00a.iph")
                    ) {
                        samples.push((data.to_vec(), img));
                    }
                    total += pixels.len();
                    delete(&mut cell);
                }
                println!(
                    "{file:?}: {} images, {total} pixels match IPFDLL_ReadIPF",
                    entries.len()
                );
            }
            if std::env::var_os("MODERN_AOI_HD_DIR").is_some() {
                if profile.is_empty() {
                    render::verify(proxy, ipf, samples);
                }
                window::mock(proxy);
                text::verify(proxy, &profile);
            }
        }
    }
}
