//! File redirection stays installed through shutdown, including after WM_NCDESTROY.
use super::*;
use std::path::{Component, Path, Prefix};
use windows_sys::Win32::{
    Foundation::ERROR_INVALID_NAME, Globalization::*, Storage::FileSystem as fs,
};

fn clean(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => (),
            Component::ParentDir => {
                result.pop();
            }
            Component::Prefix(prefix) => match prefix.kind() {
                Prefix::VerbatimDisk(drive) => result.push(format!("{}:", char::from(drive))),
                Prefix::VerbatimUNC(server, share) => {
                    result.push(r"\\");
                    result.push(server);
                    result.push(share);
                }
                _ => result.push(part),
            },
            _ => result.push(part),
        }
    }
    result
}

fn redirected(game: &Path, root: &Path, path: &Path) -> Option<PathBuf> {
    let game = clean(game);
    let absolute = clean(&game.join(path));
    let mut parts = absolute.components();
    for parent in game.components() {
        let a = parts.next()?.as_os_str();
        let b = parent.as_os_str();
        if !a.eq_ignore_ascii_case(b) {
            let a: Vec<_> = a.encode_wide().collect();
            let b: Vec<_> = b.encode_wide().collect();
            if unsafe {
                CompareStringOrdinal(a.as_ptr(), a.len() as i32, b.as_ptr(), b.len() as i32, 1)
            } != CSTR_EQUAL
            {
                return None;
            }
        }
    }
    let relative = parts.as_path();
    if !["Ags4.ini", "Ags5.ini"]
        .iter()
        .any(|ini| relative.as_os_str().eq_ignore_ascii_case(ini))
        && !relative.components().any(|part| {
            let s = part.as_os_str().to_string_lossy();
            let s = s
                .split(':')
                .next()
                .unwrap_or("")
                .trim_end_matches([' ', '.']);
            s.rsplit_once('.')
                .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("sav"))
        })
    {
        return None;
    }
    Some(root.join(relative))
}

fn code_page() -> u32 {
    if unsafe { fs::AreFileApisANSI() } != 0 {
        CP_ACP
    } else {
        CP_OEMCP
    }
}

unsafe fn decode(ptr: u32, ansi: bool) -> Option<OsString> {
    unsafe {
        if ansi {
            let cp = code_page();
            let n = MultiByteToWideChar(
                cp,
                MB_ERR_INVALID_CHARS,
                ptr as _,
                -1,
                std::ptr::null_mut(),
                0,
            );
            if n <= 0 {
                return None;
            }
            let mut buf = vec![0u16; n as usize];
            if MultiByteToWideChar(cp, MB_ERR_INVALID_CHARS, ptr as _, -1, buf.as_mut_ptr(), n) != n
            {
                return None;
            }
            Some(OsString::from_wide(&buf[..buf.len() - 1]))
        } else {
            let mut n = 0;
            let p = ptr as *const u16;
            while n < 32768 && p.add(n).read_unaligned() != 0 {
                n += 1;
            }
            if n == 32768 {
                return None;
            }
            let mut buf = vec![0u16; n];
            std::ptr::copy_nonoverlapping(p.cast::<u8>(), buf.as_mut_ptr().cast(), n * 2);
            Some(OsString::from_wide(&buf))
        }
    }
}

enum Name {
    Original(u32),
    Wide(Vec<u16>),
    Ansi(Vec<u8>),
}
impl Name {
    fn ptr(&self) -> u32 {
        match self {
            Self::Original(p) => *p,
            Self::Wide(v) => v.as_ptr() as u32,
            Self::Ansi(v) => v.as_ptr() as u32,
        }
    }
    unsafe fn map(api: &str, ptr: u32, ansi: bool) -> Option<Self> {
        let cfg = config::get();
        let Some(root) = cfg.save_dir.as_deref() else {
            return Some(Self::Original(ptr));
        };
        if ptr == 0 {
            return Some(Self::Original(ptr));
        }
        let input = unsafe { decode(ptr, ansi) }?;
        let Some(dest) = redirected(&cfg.game_dir, root, Path::new(&input)) else {
            return Some(Self::Original(ptr));
        };
        if LOG.get().is_some() {
            log(format_args!(
                "save_redirect\t{api}\t{}",
                diagnostics::field(&dest.strip_prefix(root).ok()?.to_string_lossy())
            ));
        }
        let wide: Vec<u16> = dest.as_os_str().encode_wide().chain([0]).collect();
        if !ansi {
            return Some(Self::Wide(wide));
        }
        let cp = code_page();
        let convert = |p, n| unsafe {
            WideCharToMultiByte(
                cp,
                0,
                wide.as_ptr(),
                -1,
                p,
                n,
                std::ptr::null(),
                std::ptr::null_mut(),
            )
        };
        let n = convert(std::ptr::null_mut(), 0);
        if n <= 0 {
            return None;
        }
        let mut bytes = vec![0; n as usize];
        if convert(bytes.as_mut_ptr(), n) != n
            || unsafe { decode(bytes.as_ptr() as u32, true) }? != dest.as_os_str()
        {
            return None;
        }
        Some(Self::Ansi(bytes))
    }
}

// All arguments and return values here are one word in the PE32 ABI.
// Keep native A/W result structures and the callee's last-error value.
unsafe fn mapped(
    api: &str,
    first: u32,
    second: u32,
    failure: u32,
    call: impl FnOnce(u32, u32) -> u32,
) -> u32 {
    unsafe {
        let previous = GetLastError();
        let ansi = api.ends_with('A');
        let (Some(a), Some(b)) = (Name::map(api, first, ansi), Name::map(api, second, ansi)) else {
            SetLastError(ERROR_INVALID_NAME);
            return failure;
        };
        SetLastError(previous);
        let result = call(a.ptr(), b.ptr());
        let error = GetLastError();
        drop((a, b));
        SetLastError(error);
        result
    }
}

// AGS uses the profile APIs as well as ordinary file I/O for settings.
macro_rules! profile {
    ($api:ident($($arg:ident),+)) => {
        #[allow(non_snake_case)]
        unsafe extern "system" fn $api($($arg:u32,)+ path:u32)->u32 {
            unsafe {
                mapped(stringify!($api),path,0,0,|p,_| {
                    windows_sys::Win32::System::WindowsProgramming::$api($($arg as _,)+p as _) as u32
                })
            }
        }
    };
}
profile!(GetPrivateProfileIntW(section, key, default));
profile!(GetPrivateProfileStringW(section, key, default, buf, size));
profile!(WritePrivateProfileStringW(section, key, value));

macro_rules! files {
    ($($api:ident($path:ident $(,$arg:ident)*) => $failure:expr;)+
     @pairs $($pair:ident($from:ident,$to:ident $(,$extra:ident)*);)+) => {
        $(
            #[allow(non_snake_case)]
            unsafe extern "system" fn $api($path:u32,$($arg:u32),*)->u32 {
                unsafe {mapped(stringify!($api),$path,0,$failure,|p,_|fs::$api(p as _,$($arg as _),*) as u32)}
            }
        )+
        $(
            #[allow(non_snake_case)]
            unsafe extern "system" fn $pair($from:u32,$to:u32,$($extra:u32),*)->u32 {
                unsafe {mapped(stringify!($pair),$from,$to,0,|a,b|fs::$pair(a as _,b as _,$($extra as _),*) as u32)}
            }
        )+
        pub(super) unsafe fn bind(data:&Imports)->Option<usize>{
            let kernel=unsafe{GetModuleHandleA(c"kernel32.dll".as_ptr().cast())};
            let mut count=0;
            for (name,target) in [
                ("GetPrivateProfileIntW", GetPrivateProfileIntW as *const () as usize),
                ("GetPrivateProfileStringW", GetPrivateProfileStringW as *const () as usize),
                ("WritePrivateProfileStringW", WritePrivateProfileStringW as *const () as usize),
                ("CreateFileW",open_w as *const () as usize),
                ("CreateFileA",open_a as *const () as usize),
                $((stringify!($api),$api as *const () as usize),)+
                $((stringify!($pair),$pair as *const () as usize),)+
            ]{
                if let Some(slot)=data.slot(b"kernel32.dll",name.as_bytes()){
                    let symbol=CString::new(name).ok()?;
                    let native=unsafe{GetProcAddress(kernel,symbol.as_ptr().cast())}?;
                    if unsafe{*slot}!=native as usize || !unsafe{replace(slot,target)}{
                        log(format_args!("save_bind_failed\t{name}"));
                        return None;
                    }
                    count+=1;
                }
            }
            Some(count)
        }
    };
}

macro_rules! open {
    ($wrapper:ident,$api:ident,$ansi:expr) => {
        unsafe extern "system" fn $wrapper(
            path: u32,
            access: u32,
            share: u32,
            security: u32,
            mode: u32,
            flags: u32,
            template: u32,
        ) -> u32 {
            let h = unsafe {
                mapped(stringify!($api), path, 0, u32::MAX, |p, _| {
                    fs::$api(
                        p as _,
                        access,
                        share,
                        security as _,
                        mode,
                        flags,
                        template as _,
                    ) as u32
                })
            };
            track_open(h, path, mode, $ansi)
        }
    };
}
open!(open_w, CreateFileW, false);
open!(open_a, CreateFileA, true);
files! {
    CreateDirectoryW(path,security)=>0;
    CreateDirectoryA(path,security)=>0;
    RemoveDirectoryW(path)=>0;
    RemoveDirectoryA(path)=>0;
    DeleteFileW(path)=>0;
    DeleteFileA(path)=>0;
    GetFileAttributesW(path)=>u32::MAX;
    GetFileAttributesA(path)=>u32::MAX;
    SetFileAttributesW(path,attributes)=>0;
    SetFileAttributesA(path,attributes)=>0;
    GetFileAttributesExW(path,level,info)=>0;
    GetFileAttributesExA(path,level,info)=>0;
    FindFirstFileW(path,info)=>u32::MAX;
    FindFirstFileA(path,info)=>u32::MAX;
    FindFirstFileExW(path,level,info,search,filter,flags)=>u32::MAX;
    FindFirstFileExA(path,level,info,search,filter,flags)=>u32::MAX;
    @pairs
    MoveFileW(from,to);
    MoveFileA(from,to);
    MoveFileExW(from,to,flags);
    MoveFileExA(from,to,flags);
    CopyFileW(from,to,fail);
    CopyFileA(from,to,fail);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_boundaries() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("Demo");
        let root = tmp.path().join("isolated");
        let route = |p: &Path| redirected(&game, &root, p);
        for (path, want) in [
            ("aGs5.InI", "aGs5.InI"),
            ("file.SAV", "file.SAV"),
            ("./data.Sav/sub/slot.dat", "data.Sav/sub/slot.dat"),
            ("file.sav:stream", "file.sav:stream"),
            ("data.sav/*.dat", "data.sav/*.dat"),
            ("*.sav", "*.sav"),
            ("unused/../data.sav/item", "data.sav/item"),
            ("nested/demo.sav/item", "nested/demo.sav/item"),
            ("保存.sav/空 白.dat", "保存.sav/空 白.dat"),
        ] {
            assert_eq!(route(Path::new(path)), Some(root.join(want)));
            assert_eq!(route(&game.join(path)), Some(root.join(want)));
        }
        let alt = tmp.path().join("DEMO").join("sample.sav");
        assert_eq!(route(&alt), Some(root.join("sample.sav")));
        let extended = PathBuf::from(format!(r"\\?\{}", alt.display()));
        assert_eq!(route(&extended), Some(root.join("sample.sav")));
        for path in [
            "sub/Ags5.ini",
            "other.ini",
            "fake.sav.bak",
            "foo.savfile/sub",
            "a.vfs",
            "data.sav/../file",
            "../Demo2/test.sav",
            "../outside.sav",
        ] {
            assert_eq!(route(Path::new(path)), None);
        }
        assert_eq!(route(&root.join("sample.sav")), None);
    }

    #[test]
    fn file_apis() {
        if std::env::var_os("ACV_TEST_SAVE_FILES").is_none() {
            let tmp = tempfile::tempdir().unwrap();
            let game = tmp.path().join("input");
            let root = tmp.path().join("private");
            std::fs::create_dir_all(game.join("demo.sav")).unwrap();
            std::fs::create_dir(&root).unwrap();
            std::fs::write(game.join("demo.sav/slot"), b"original").unwrap();
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "hooks::saves::tests::file_apis"])
                .current_dir(&game)
                .env("ACV_TEST_SAVE_FILES", "1")
                .env("MODERN_AOI_SAVE_DIR", &root)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stdout)
            );
            assert!(root.join("proof.sav").is_file());
            assert_eq!(
                std::fs::read(game.join("demo.sav/slot")).unwrap(),
                b"original"
            );
            assert_eq!(std::fs::read_dir(&game).unwrap().count(), 1);
            return;
        }
        let game = std::env::current_dir().unwrap();
        config::init(&game);
        let root = config::get().save_dir.as_ref().unwrap();
        let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
        let dir = wide(&game.join("demo.sav"));
        let slot = wide(&game.join("demo.sav/slot"));
        let alt = wide(&game.join("demo.sav/other"));
        let glob = wide(&game.join("demo.sav/*"));
        let dir = dir.as_ptr() as u32;
        let slot = slot.as_ptr() as u32;
        let alt = alt.as_ptr() as u32;
        let glob = glob.as_ptr() as u32;
        let a = c"demo.sav/slot".as_ptr() as u32;
        let b = c"demo.sav/other".as_ptr() as u32;
        let pattern = c"demo.sav/*".as_ptr() as u32;
        unsafe {
            let ini = wide(&game.join("Ags5.ini"));
            let ini = ini.as_ptr() as u32;
            let section = windows_sys::w!("test") as u32;
            let key = windows_sys::w!("key") as u32;
            let value = windows_sys::w!("42") as u32;
            assert_ne!(WritePrivateProfileStringW(section, key, value, ini), 0);
            assert!(root.join("Ags5.ini").is_file());
            assert_eq!(GetPrivateProfileIntW(section, key, 0, ini), 42);
            let mut buf = [0u16; 8];
            assert_eq!(
                GetPrivateProfileStringW(section, key, 0, buf.as_mut_ptr() as u32, 8, ini),
                2
            );
            assert_eq!(&buf[..2], &[52, 50]);
            assert_eq!(GetFileAttributesW(slot), u32::MAX);
            assert_ne!(CreateDirectoryW(dir, 0), 0);
            assert_eq!(CreateDirectoryA(c"demo.sav".as_ptr() as u32, 0), 0);
            assert_eq!(
                GetLastError(),
                windows_sys::Win32::Foundation::ERROR_ALREADY_EXISTS
            );
            let h = open_w(slot, 0x40000000, 0, 0, fs::CREATE_ALWAYS, 0, 0);
            assert_ne!(h, u32::MAX);
            windows_sys::Win32::Foundation::CloseHandle(h as _);
            let h = open_a(a, 0x80000000, 1, 0, fs::OPEN_EXISTING, 0, 0);
            assert_ne!(h, u32::MAX);
            windows_sys::Win32::Foundation::CloseHandle(h as _);
            assert!(root.join("demo.sav/slot").exists());
            assert_ne!(GetFileAttributesA(a), u32::MAX);
            let mut info = fs::WIN32_FILE_ATTRIBUTE_DATA::default();
            let ptr = std::ptr::from_mut(&mut info) as u32;
            assert_ne!(GetFileAttributesExA(a, 0, ptr), 0);
            assert_ne!(GetFileAttributesExW(slot, 0, ptr), 0);
            let mut aw = fs::WIN32_FIND_DATAW::default();
            let mut aa = fs::WIN32_FIND_DATAA::default();
            let w = std::ptr::from_mut(&mut aw) as u32;
            let narrow = std::ptr::from_mut(&mut aa) as u32;
            for handle in [
                FindFirstFileW(glob, w),
                FindFirstFileA(pattern, narrow),
                FindFirstFileExW(glob, 0, w, 0, 0, 0),
                FindFirstFileExA(pattern, 0, narrow, 0, 0, 0),
            ] {
                assert_ne!(handle, u32::MAX);
                fs::FindClose(handle as _);
            }
            assert_ne!(MoveFileA(a, b), 0);
            assert_ne!(MoveFileW(alt, slot), 0);
            assert_ne!(MoveFileExW(slot, alt, 0), 0);
            assert_ne!(MoveFileExA(b, a, 0), 0);
            assert_ne!(CopyFileW(slot, alt, 1), 0);
            assert_ne!(DeleteFileA(b), 0);
            assert_ne!(DeleteFileW(slot), 0);
            assert_ne!(RemoveDirectoryW(dir), 0);
            assert_ne!(CreateDirectoryA(c"demo.sav".as_ptr() as u32, 0), 0);
            assert_ne!(RemoveDirectoryA(c"demo.sav".as_ptr() as u32), 0);
            let h = open_a(
                c"proof.sav".as_ptr() as u32,
                0x40000000,
                0,
                0,
                fs::CREATE_ALWAYS,
                0,
                0,
            );
            assert_ne!(h, u32::MAX);
            windows_sys::Win32::Foundation::CloseHandle(h as _);
        }
    }
}
