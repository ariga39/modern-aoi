//! Replace only the fixture DLL's final OS calls. Never warp a desktop pointer.
use super::{GetModuleHandleA, GetProcAddress, ordinal};
use std::{
    cell::Cell,
    mem::transmute,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{Memory::*, StationsAndDesktops::*},
    UI::WindowsAndMessaging::*,
};

pub unsafe fn isolate() {
    let game = std::env::var("MODERN_AOI_PROBE").unwrap_or_default();
    let data = match game.as_str() {
        "" => include_str!("../../../profiles/dragon.toml"),
        "green" => include_str!("../../../profiles/green.toml"),
        "sounan" => include_str!("../../../profiles/sounan.toml"),
        _ => panic!("Unknown probe profile"),
    };
    let layout = aoi_assets::profile::Adm::decode(&data[data.find("[adm]").unwrap()..])
        .expect("Invalid probe layout");
    unsafe {
        std::env::set_var("MODERN_AOI_ADM", layout.encode());
    }
    unsafe {
        let name: Vec<_> = format!("ModernAoiProbe{}\0", std::process::id())
            .encode_utf16()
            .collect();
        let desktop = CreateDesktopW(name.as_ptr(), null(), null(), 0, 0xf01ff, null());
        assert!(!desktop.is_null());
        assert_ne!(SetThreadDesktop(desktop), 0);
        SetProcessDPIAware();
    }
}
unsafe fn replace(proxy: usize, dll: &std::ffi::CStr, name: &std::ffi::CStr, adapter: usize) {
    unsafe {
        let original = GetProcAddress(GetModuleHandleA(dll.as_ptr().cast()), name.as_ptr().cast());
        assert_ne!(original, 0);
        // Search the loaded import table for the original function.
        let dir = (proxy + *((proxy + 0x3c) as *const usize) + 0xd8) as *const usize;
        let base = (proxy + *dir) as *mut usize;
        let slot = (0..*dir.add(1) / 4)
            .map(|i| base.add(i))
            .find(|p| **p == original)
            .unwrap();
        let mut old = 0;
        assert_ne!(VirtualProtect(slot.cast(), 4, PAGE_READWRITE, &mut old), 0);
        *slot = adapter;
        assert_ne!(VirtualProtect(slot.cast(), 4, old, &mut old), 0);
    }
}
thread_local! {static CURSOR:Cell<POINT>=const{Cell::new(POINT{x:0,y:0})};}
extern "system" fn cursor(x: i32, y: i32) -> i32 {
    CURSOR.set(POINT { x, y });
    1
}
extern "system" fn get_cursor(out: *mut POINT) -> i32 {
    unsafe { *out = CURSOR.get() };
    1
}
extern "system" fn message(_: HWND, body: *const u16, title: *const u16, _: u32) -> i32 {
    let matches = |ptr: *const u16, text: &str| {
        text.encode_utf16()
            .chain([0])
            .enumerate()
            .all(|(i, v)| unsafe { *ptr.add(i) == v })
    };
    if matches(body, "ゲームを終了しますか？") && matches(title, "ゲームの終了") {
        42
    } else {
        0
    }
}
// Observe the intermediate clears themselves. Checking the final frame
// alone cannot detect a full black flash immediately before StretchDIBits.
thread_local! {
    static CLEARS: Cell<Vec<RECT>> = const { Cell::new(Vec::new()) };
}
unsafe extern "system" fn pat_blt(dc: HDC, x: i32, y: i32, w: i32, h: i32, op: u32) -> i32 {
    unsafe {
        if op == BLACKNESS && GetObjectType(dc) != OBJ_MEMDC as u32 {
            let mut rects = CLEARS.take();
            rects.push(RECT {
                left: x,
                top: y,
                right: x + w,
                bottom: y + h,
            });
            CLEARS.set(rects);
        }
        PatBlt(dc, x, y, w, h, op)
    }
}

pub unsafe fn mock(proxy: usize) {
    unsafe {
        replace(
            proxy,
            c"gdi32.dll",
            c"PatBlt",
            pat_blt as *const () as usize,
        );
        for (name, adapter) in [
            (c"SetCursorPos", cursor as *const () as usize),
            (c"GetCursorPos", get_cursor as *const () as usize),
            (c"MessageBoxW", message as *const () as usize),
        ] {
            replace(proxy, c"user32.dll", name, adapter);
        }
    }
}
extern "system" fn unavailable(
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
    _: usize,
) -> i32 {
    0x887a0004u32 as i32
}
pub unsafe fn fail_device(proxy: usize) {
    unsafe {
        replace(
            proxy,
            c"d3d11.dll",
            c"D3D11CreateDeviceAndSwapChain",
            unavailable as *const () as usize,
        )
    }
}
pub unsafe fn verify(
    proxy: usize,
    ags: usize,
    layout: &aoi_assets::profile::Adm,
    hwnd: HWND,
    screen: usize,
    expect_gdi: bool,
) {
    unsafe {
        let refresh: extern "system" fn(usize, HDC, *const RECT) = transmute(ordinal(proxy, 16));
        let full: extern "system" fn(usize, i32, i32) -> i32 = transmute(ordinal(proxy, 10));
        let mouse: extern "system" fn(usize, *mut i32, *mut i32) -> i32 =
            transmute(ordinal(proxy, 63));
        let rect = || {
            let mut r = RECT::default();
            GetWindowRect(hwnd, &mut r);
            (r.left, r.top, r.right, r.bottom)
        };
        SetWindowPos(
            hwnd,
            null_mut(),
            15,
            25,
            1350,
            836,
            SWP_NOACTIVATE | SWP_NOZORDER,
        );
        assert_eq!(SendMessageW(hwnd, WM_ERASEBKGND, 0, 0), 1);
        CLEARS.take();
        refresh(screen, null_mut(), null());
        let bars = CLEARS.take();
        if expect_gdi {
            // The second pass injects a D3D device failure, forcing GDI.
            let mut client = RECT::default();
            assert_ne!(GetClientRect(hwnd, &mut client), 0);
            let width = client.bottom * 4 / 3;
            let left = (client.right - width) / 2;
            assert!(left > 0);
            assert_eq!(bars.len(), 2);
            for bar in bars {
                assert!(bar.right <= left || bar.left >= left + width);
            }
        }
        let before = rect();
        let style = GetWindowLongW(hwnd, GWL_STYLE);
        let (w, h) = if layout.game == "dragon" {
            (640, 480)
        } else {
            (800, 600)
        };
        if layout.game == "dragon" {
            let body = encoding_rs::SHIFT_JIS.encode("ゲームを終了しますか？\0").0;
            let title = encoding_rs::SHIFT_JIS.encode("ゲームの終了\0").0;
            for slot in [
                ags + layout.ags.message,
                GetModuleHandleA(c"AoiLib.dll".as_ptr().cast()) + layout.extra.message,
            ] {
                let prompt: extern "system" fn(HWND, *const u8, *const u8, u32) -> i32 =
                    transmute(*(slot as *const usize));
                assert_eq!(prompt(hwnd, body.as_ptr(), title.as_ptr(), 0), 42);
            }
        } else {
            let slot = layout.ags.cursor;
            let set: extern "system" fn(i32, i32) -> i32 =
                transmute(*((ags + slot) as *const usize));
            for (x, y) in [(0, 0), (137, 231), (799, 599)] {
                let mut p = POINT { x, y };
                ClientToScreen(hwnd, &mut p);
                assert_ne!(set(p.x, p.y), 0);
                let (mut a, mut b) = (0, 0);
                assert_eq!(mouse(screen, &mut a, &mut b), 1);
                assert_eq!((a, b), (x, y));
            }
        }
        for api in [false, true] {
            if api {
                assert_ne!(full(screen, w, h), 0)
            } else {
                SendMessageW(hwnd, WM_SYSKEYDOWN, 13, 1 << 29);
            }
            assert_ne!(GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_POPUP, 0);
            let mut monitor = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as _,
                ..Default::default()
            };
            GetMonitorInfoW(
                MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST),
                &mut monitor,
            );
            let r = monitor.rcMonitor;
            assert_eq!(rect(), (r.left, r.top, r.right, r.bottom));
            refresh(screen, null_mut(), null());
            if api {
                assert_ne!(full(screen, 0, 0), 0)
            } else {
                SendMessageW(hwnd, WM_SYSKEYDOWN, 13, 1 << 29);
            }
            assert_eq!(rect(), before);
            assert_eq!(GetWindowLongW(hwnd, GWL_STYLE), style);
            refresh(screen, null_mut(), null());
        }
    }
}
