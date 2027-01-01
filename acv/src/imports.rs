//! Read only the mapped PE32 headers and import metadata of this process.
use super::*;
use windows_sys::Win32::System::ProcessStatus::{GetModuleInformation, MODULEINFO};

struct Image {
    base: u32,
    size: u32,
}
impl Image {
    fn address(&self, rva: u32, n: u32) -> Option<u32> {
        (rva.checked_add(n)? <= self.size).then_some(self.base.checked_add(rva)?)
    }
    fn words<const N: usize>(&self, rva: u32) -> Option<[u32; N]> {
        read(self.address(rva, (N * 4) as u32)?)
    }
    fn name(&self, rva: u32) -> Option<Vec<u8>> {
        let mut buf = [0u8; 128];
        let n = self.size.checked_sub(rva)?.min(buf.len() as u32);
        if n == 0 || !copy(self.address(rva, n)?, buf.as_mut_ptr().cast(), n as usize) {
            return None;
        }
        let end = buf[..n as usize].iter().position(|&b| b == 0)?;
        Some(buf[..end].to_vec())
    }
}

pub(super) struct Imports {
    image: Image,
    descriptors: Vec<(Vec<u8>, u32, u32)>,
}
impl Imports {
    pub(super) fn loaded(m: *mut c_void) -> Option<Self> {
        let mut info = MODULEINFO::default();
        if unsafe {
            GetModuleInformation(
                GetCurrentProcess(),
                m,
                &mut info,
                size_of::<MODULEINFO>() as _,
            )
        } == 0
            || info.lpBaseOfDll != m
        {
            return None;
        }
        Self::parse(m as u32, info.SizeOfImage)
    }
    pub(super) fn parse(base: u32, size: u32) -> Option<Self> {
        if !base.is_multiple_of(4) {
            return None;
        }
        base.checked_add(size)?;
        let mut image = Image { base, size };
        let dos = image.words::<16>(0)?;
        if dos[0] as u16 != 0x5a4d || dos[15] < 64 {
            return None;
        }
        let nt = image.words::<6>(dos[15])?;
        let optional = dos[15].checked_add(24)?;
        let len = nt[5] & 0xffff;
        if nt[0] != 0x4550 || nt[1] as u16 != 0x14c || len < 112 {
            return None;
        }
        image.address(optional, len)?;
        let pe = image.words::<28>(optional)?;
        if pe[0] as u16 != 0x10b
            || pe[14] > size
            || pe[15] > pe[14]
            || optional + len > pe[15]
            || pe[23] < 2
        {
            return None;
        }
        image.size = pe[14];
        let (start, bytes) = (pe[26], pe[27]);
        if start == 0 || bytes < 20 {
            return None;
        }
        image.address(start, bytes)?;
        let mut descriptors = Vec::new();
        for i in 0..(bytes / 20).min(4096) {
            let row = image.words::<5>(start + i * 20)?;
            if row == [0; 5] {
                return Some(Self { image, descriptors });
            }
            if row[3] == 0 || row[4] == 0 {
                return None;
            }
            let mut name = image.name(row[3])?;
            name.make_ascii_lowercase();
            descriptors.push((name, row[0], row[4]));
        }
        None
    }
    pub(super) fn engine(&self) -> bool {
        self.descriptors.iter().any(|(n, _, _)| {
            matches!(
                n.as_slice(),
                b"ags4.dll"
                    | b"ags5.dll"
                    | b"aoi4.dll"
                    | b"aoi5.dll"
                    | b"pgsvtd.dll"
                    | b"pgsv.dll"
                    | b"aoicmp4.dll"
                    | b"aoicmp5.dll"
            )
        })
    }
    pub(super) fn slot(&self, dll: &[u8], symbol: &[u8]) -> Option<*mut usize> {
        let (_, names, iat) = self
            .descriptors
            .iter()
            .find(|(n, _, _)| n.eq_ignore_ascii_case(dll))?;
        if *names == 0 || !iat.is_multiple_of(4) {
            return None;
        }
        // A missing original thunk table cannot establish a named import.
        for offset in (0..65536).step_by(4) {
            let [hint] = self.image.words(names.checked_add(offset)?)?;
            if hint == 0 {
                return None;
            }
            if hint & 0x80000000 != 0 {
                continue;
            }
            let name = hint.checked_add(2)?;
            let mut buf = [0u8; 128];
            let len = symbol.len() + 1;
            if len > buf.len()
                || !copy(
                    self.image.address(name, len as u32)?,
                    buf.as_mut_ptr().cast(),
                    len,
                )
            {
                return None;
            }
            if buf[..symbol.len()] == *symbol && buf[symbol.len()] == 0 {
                let addr = self.image.address(iat.checked_add(offset)?, 4)?;
                read::<1>(addr)?;
                return Some(addr as *mut usize);
            }
        }
        None
    }
}
