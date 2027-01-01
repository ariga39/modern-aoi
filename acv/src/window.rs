use crate::{hooks, log, tick};
use std::sync::Mutex;
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{
        HiDpi::*,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};
#[path = "../../proxy/src/borderless.rs"]
mod borderless;
use borderless::*;
#[derive(Clone, Copy)]
struct View {
    hwnd: u32,
    size: [u32; 2],
}
static VIEW: Mutex<Option<View>> = Mutex::new(None);
fn view() -> Option<View> {
    *VIEW.lock().unwrap()
}
pub fn dpi() {
    unsafe {
        let ok = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        log(format_args!(
            "dpi_request\t{ok}\tawareness={}",
            GetAwarenessFromDpiAwarenessContext(GetThreadDpiAwarenessContext())
        ));
    }
}
fn ratio([w, h]: [u32; 2]) -> (i32, i32) {
    let (mut a, mut b) = (w, h);
    while b != 0 {
        (a, b) = (b, a % b)
    }
    ((w / a) as _, (h / a) as _)
}
pub(crate) fn fit(size: [u32; 2], w: i32, h: i32) -> RECT {
    let (x, y) = ratio(size);
    let k = (w / x).min(h / y);
    if k < 1 {
        return RECT {
            left: 0,
            top: 0,
            right: w.max(1),
            bottom: h.max(1),
        };
    }
    let left = (w - k * x) / 2;
    let top = (h - k * y) / 2;
    RECT {
        left,
        top,
        right: left + k * x,
        bottom: top + k * y,
    }
}
fn client(hwnd: HWND) -> RECT {
    unsafe {
        let mut r = RECT::default();
        GetClientRect(hwnd, &mut r);
        r
    }
}
fn project(v: View, p: POINT, r: RECT, inverse: bool) -> POINT {
    let axis = |q: i32, start: i32, end: i32, logical: u32| {
        let length = i64::from(end - start);
        let n = i64::from(logical);
        if inverse {
            ((i64::from(q) - i64::from(start)) * n).div_euclid(length) as i32
        } else {
            start + (((2 * i64::from(q) + 1) * length).div_euclid(2 * n)) as i32
        }
    };
    POINT {
        x: axis(p.x, r.left, r.right, v.size[0]),
        y: axis(p.y, r.top, r.bottom, v.size[1]),
    }
}
fn bounds(v: View) -> RECT {
    let c = client(v.hwnd as _);
    fit(v.size, c.right, c.bottom)
}
fn screen(p: &mut POINT, inverse: bool) {
    unsafe {
        if let Some(v) = view()
            && IsIconic(v.hwnd as _) == 0
            && ScreenToClient(v.hwnd as _, p) != 0
        {
            *p = project(v, *p, bounds(v), inverse);
            ClientToScreen(v.hwnd as _, p);
        }
    }
}
pub unsafe extern "system" fn cursor(p: *mut POINT) -> i32 {
    unsafe {
        if crate::harness::active()
            && !p.is_null()
            && let Some(v) = view()
        {
            let (x, y) = crate::harness::cursor();
            *p = POINT { x, y };
            return ClientToScreen(v.hwnd as _, p);
        }
        let ok = GetCursorPos(p);
        if ok != 0 {
            screen(&mut *p, true)
        }
        ok
    }
}
pub unsafe extern "system" fn warp(x: i32, y: i32) -> i32 {
    if crate::harness::active() {
        if let Some(v) = view() {
            let mut point = POINT { x, y };
            if unsafe { ScreenToClient(v.hwnd as _, &mut point) } != 0 {
                crate::harness::set_cursor(point.x, point.y);
            }
        }
        return 1;
    }
    let mut p = POINT { x, y };
    screen(&mut p, false);
    unsafe { SetCursorPos(p.x, p.y) }
}
pub fn logical_to_lparam(x: i32, y: i32) -> isize {
    let p = if let Some(v) = view() {
        project(v, POINT { x, y }, bounds(v), false)
    } else {
        POINT { x, y }
    };
    (p.x as u16 as u32 | ((p.y as u16 as u32) << 16)) as isize
}
pub unsafe extern "system" fn async_key_state(vk: i32) -> i16 {
    if crate::harness::active() {
        return crate::harness::key_state(vk, true);
    }
    unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(vk) }
}
pub unsafe extern "system" fn key_state(vk: i32) -> i16 {
    if crate::harness::active() {
        return crate::harness::key_state(vk, false);
    }
    unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyState(vk) }
}
pub unsafe extern "system" fn foreground_window() -> HWND {
    if crate::harness::active() {
        let h = crate::harness::hwnd();
        if h != 0 {
            return h as HWND;
        }
    }
    unsafe { GetForegroundWindow() }
}
pub unsafe extern "system" fn active_window() -> HWND {
    if crate::harness::active() {
        let h = crate::harness::hwnd();
        if h != 0 {
            return h as HWND;
        }
    }
    unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow() }
}
pub unsafe extern "system" fn focus_window() -> HWND {
    if crate::harness::active() {
        let h = crate::harness::hwnd();
        if h != 0 {
            return h as HWND;
        }
    }
    unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus() }
}
pub unsafe extern "system" fn show_window(hwnd: HWND, cmd: i32) -> i32 {
    unsafe {
        SetWindowLongW(
            hwnd,
            GWL_EXSTYLE,
            GetWindowLongW(hwnd, GWL_EXSTYLE) | WS_EX_NOACTIVATE as i32,
        );
        ShowWindow(
            hwnd,
            if cmd == SW_HIDE {
                cmd
            } else {
                SW_SHOWNOACTIVATE
            },
        )
    }
}
pub unsafe extern "system" fn request_foreground(_: HWND) -> i32 {
    1
}
pub unsafe extern "system" fn request_focus(hwnd: HWND) -> HWND {
    hwnd
}
pub unsafe extern "system" fn message_box_w(
    hwnd: HWND,
    text: *const u16,
    caption: *const u16,
    flags: u32,
) -> i32 {
    if crate::harness::headless() {
        let read_w = |ptr: *const u16| -> String {
            if ptr.is_null() {
                return String::new();
            }
            let mut len = 0;
            while len < 1024 && unsafe { *ptr.add(len) } != 0 {
                len += 1;
            }
            String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(ptr, len) })
        };
        return crate::harness::record_popup(read_w(caption), read_w(text), flags);
    }
    unsafe { MessageBoxW(hwnd, text, caption, flags) }
}
pub unsafe extern "system" fn message_box_a(
    hwnd: HWND,
    text: *const u8,
    caption: *const u8,
    flags: u32,
) -> i32 {
    if crate::harness::headless() {
        let read_a = |ptr: *const u8| -> String {
            if ptr.is_null() {
                return String::new();
            }
            let bytes = unsafe { std::ffi::CStr::from_ptr(ptr.cast()).to_bytes() };
            String::from_utf8_lossy(bytes).into_owned()
        };
        return crate::harness::record_popup(read_a(caption), read_a(text), flags);
    }
    unsafe { MessageBoxA(hwnd, text, caption, flags) }
}
pub unsafe extern "system" fn logical(hwnd: HWND, r: *mut RECT) -> i32 {
    unsafe {
        let ok = GetClientRect(hwnd, r);
        if ok != 0
            && let Some(v) = view()
            && v.hwnd == hwnd as u32
        {
            (*r).right = v.size[0] as _;
            (*r).bottom = v.size[1] as _
        }
        ok
    }
}
fn bars(hwnd: HWND, r: RECT, c: RECT) {
    unsafe {
        let dc = GetDC(hwnd);
        if dc.is_null() {
            return;
        }
        for (x, y, w, h) in [
            (0, 0, c.right, r.top),
            (0, r.bottom, c.right, c.bottom - r.bottom),
            (0, r.top, r.left, r.bottom - r.top),
            (r.right, r.top, c.right - r.right, r.bottom - r.top),
        ] {
            if w > 0 && h > 0 {
                PatBlt(dc, x, y, w, h, BLACKNESS);
            }
        }
        ReleaseDC(hwnd, dc);
    }
}
pub fn present(id: u32, size: [u32; 2], dst: Option<RECT>) -> RECT {
    let hwnd = id as HWND;
    let c = client(hwnd);
    let r = fit(size, c.right, c.bottom);
    if r.left != 0 || r.top != 0 || r.right != c.right || r.bottom != c.bottom {
        bars(hwnd, r, c)
    }
    if let Some(d) = dst {
        let x = |q: i32| r.left + ((q as i64 * (r.right - r.left) as i64) / size[0] as i64) as i32;
        let y = |q: i32| r.top + ((q as i64 * (r.bottom - r.top) as i64) / size[1] as i64) as i32;
        return RECT {
            left: x(d.left),
            top: y(d.top),
            right: x(d.right),
            bottom: y(d.bottom),
        };
    }
    r
}
fn chrome(hwnd: HWND) -> (RECT, i32, i32) {
    unsafe {
        let mut r = RECT::default();
        GetWindowRect(hwnd, &mut r);
        let c = client(hwnd);
        (r, r.right - r.left - c.right, r.bottom - r.top - c.bottom)
    }
}
pub unsafe fn observe(hwnd: HWND) {
    unsafe {
        if hwnd.is_null() {
            return;
        }
        if SetWindowSubclass(hwnd, Some(proc), 0x414356, 0) == 0 {
            log(format_args!("subclass_failed"));
            return;
        }
        // Device creation may take several seconds after the first dispatch.
        if crate::harness::headless() {
            SetWindowLongW(
                hwnd,
                GWL_EXSTYLE,
                GetWindowLongW(hwnd, GWL_EXSTYLE) | WS_EX_NOACTIVATE as i32,
            );
        }
    }
}
fn initialize_message() -> u32 {
    static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *ID.get_or_init(|| unsafe {
        RegisterWindowMessageA(c"modern-aoi.acv.initialize".as_ptr().cast())
    })
}
pub fn attach(id: u32, size: [u32; 2]) {
    unsafe {
        let hwnd = id as HWND;
        if hwnd.is_null() {
            return;
        }
        let first = VIEW
            .lock()
            .unwrap()
            .replace(View { hwnd: id, size })
            .is_none_or(|v| v.hwnd != id);
        crate::harness::set_window(id, size);
        if !first {
            return;
        }
        // The first dispatch can precede device creation on a render thread.
        // Marshal window changes to the owner of the already observed HWND.
        if GetWindowThreadProcessId(hwnd, std::ptr::null_mut())
            == windows_sys::Win32::System::Threading::GetCurrentThreadId()
        {
            observe(hwnd);
        }
        let msg = initialize_message();
        if msg != 0 {
            PostMessageW(hwnd, msg, 0, 0);
        }
    }
}
unsafe fn initialize(hwnd: HWND, size: [u32; 2]) {
    unsafe {
        let Some(m) = monitor(hwnd) else { return };
        let work = m.rcWork;
        SetWindowLongW(
            hwnd,
            GWL_STYLE,
            GetWindowLongW(hwnd, GWL_STYLE) | WS_THICKFRAME as i32,
        );
        let (r, x, y) = chrome(hwnd);
        let scale = if crate::hd() { 2 } else { 1 };
        let f = fit(
            size,
            (work.right - work.left - x).min(size[0] as i32 * scale),
            (work.bottom - work.top - y).min(size[1] as i32 * scale),
        );
        let w = f.right - f.left + x;
        let h = f.bottom - f.top + y;
        if crate::harness::headless() {
            let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            SetWindowLongW(
                hwnd,
                GWL_EXSTYLE,
                ((style & !WS_EX_APPWINDOW) | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) as i32,
            );
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                -32000,
                -32000,
                w,
                h,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
            return;
        }
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            r.left.clamp(work.left, (work.right - w).max(work.left)),
            r.top.clamp(work.top, (work.bottom - h).max(work.top)),
            w,
            h,
            FLAGS,
        );
        if crate::config::get().fullscreen && fullscreen(hwnd, true) {
            log(format_args!("fullscreen\tstartup=true"));
            tick!(fullscreen_toggles);
        }
    }
}
use std::sync::atomic::{AtomicU32, Ordering};
static VIDEO: AtomicU32 = AtomicU32::new(0);
pub fn movie_playing() -> bool {
    VIDEO.load(Ordering::Relaxed) != 0
}
fn fit_video(v: View, child: u32) {
    if child == 0 {
        return;
    }
    unsafe {
        let mut name = [0; 64];
        let n = GetClassNameW(child as _, name.as_mut_ptr(), 64);
        if GetParent(child as _) != v.hwnd as _
            || !matches!(
                String::from_utf16_lossy(&name[..n as usize]).as_str(),
                "VideoRenderer" | "ActiveMovie Window"
            )
        {
            return;
        }
        VIDEO.store(child, Ordering::Relaxed);
        let r = present(v.hwnd, v.size, None);
        SetWindowPos(
            child as _,
            std::ptr::null_mut(),
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}
fn lparam_scan(lp: isize) -> u32 {
    let bits = lp as usize as u32;
    ((bits >> 16) & 0x7f) | if (bits & (1 << 24)) != 0 { 0x80 } else { 0 }
}
unsafe extern "system" fn proc(
    hwnd: HWND,
    msg: u32,
    wp: usize,
    mut lp: isize,
    id: usize,
    _: usize,
) -> isize {
    unsafe {
        match msg {
            WM_WINDOWPOSCHANGING if lp != 0 && crate::harness::headless() => {
                let position = &mut *(lp as *mut WINDOWPOS);
                position.flags |= SWP_NOACTIVATE;
            }
            WM_SIZE => log(format_args!(
                "WM_SIZE\thwnd={hwnd:p}\tstate={wp}\t{}x{}",
                lp & 65535,
                (lp >> 16) & 65535
            )),
            WM_DPICHANGED => log(format_args!(
                "WM_DPICHANGED\thwnd={hwnd:p}\tdpi={}x{}",
                wp & 65535,
                wp >> 16
            )),
            WM_NCDESTROY => log(format_args!("WM_NCDESTROY\thwnd={hwnd:p}")),
            _ => {}
        }
        if msg == WM_NCDESTROY {
            RemoveWindowSubclass(hwnd, Some(proc), id);
            if view().is_none_or(|v| v.hwnd == hwnd as u32) {
                VIDEO.store(0, Ordering::Relaxed);
                SAVED.set(None);
                *VIEW.lock().unwrap() = None;
                hooks::restore();
            }
        }
        if let Some(v) = view()
            && v.hwnd == hwnd as u32
        {
            if msg != 0 && msg == initialize_message() {
                initialize(hwnd, v.size);
                return 0;
            }
            if crate::com::input::fallback_active() {
                match msg {
                    WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => crate::com::input::enqueue(1, true),
                    WM_LBUTTONUP => crate::com::input::enqueue(1, false),
                    WM_RBUTTONDOWN | WM_RBUTTONDBLCLK => crate::com::input::enqueue(2, true),
                    WM_RBUTTONUP => crate::com::input::enqueue(2, false),
                    WM_MBUTTONDOWN | WM_MBUTTONDBLCLK => crate::com::input::enqueue(4, true),
                    WM_MBUTTONUP => crate::com::input::enqueue(4, false),
                    WM_MOUSEWHEEL => {
                        crate::com::input::enqueue_wheel(((wp >> 16) as u16) as i16);
                    }
                    WM_KEYDOWN if (lp & (1 << 30)) == 0 => {
                        crate::com::input::enqueue_scan(lparam_scan(lp), true);
                    }
                    WM_KEYUP | WM_SYSKEYUP => {
                        crate::com::input::enqueue_scan(lparam_scan(lp), false);
                    }
                    _ => {}
                }
            }
            match msg {
                WM_PARENTNOTIFY if wp as u32 & 65535 == WM_CREATE => fit_video(v, lp as u32),
                WM_PARENTNOTIFY if wp as u32 & 65535 == WM_DESTROY => {
                    let _ =
                        VIDEO.compare_exchange(lp as u32, 0, Ordering::Relaxed, Ordering::Relaxed);
                }

                WM_SYSKEYDOWN => {
                    if let Some(on) = alt_enter(wp, lp, SAVED.get().is_some()) {
                        if on != SAVED.get().is_some() {
                            let ok = fullscreen(hwnd, on);
                            log(format_args!("Alt+Enter\tfullscreen={on}\tok={ok}"));
                            if ok {
                                tick!(fullscreen_toggles);
                            }
                        }
                        return 0;
                    }
                    if crate::com::input::fallback_active() && (lp & (1 << 30)) == 0 {
                        crate::com::input::enqueue_scan(lparam_scan(lp), true);
                    }
                }
                WM_DPICHANGED if lp != 0 && SAVED.get().is_none() => {
                    let r = *(lp as *const RECT);
                    SetWindowPos(
                        hwnd,
                        std::ptr::null_mut(),
                        r.left,
                        r.top,
                        r.right - r.left,
                        r.bottom - r.top,
                        FLAGS,
                    );
                    return 0;
                }
                WM_ACTIVATEAPP if crate::harness::active() && wp == 0 => return 0,
                WM_ACTIVATE if crate::harness::active() && (wp & 0xffff) == 0 => return 0,
                WM_KILLFOCUS if crate::harness::active() => return 0,
                WM_NCACTIVATE if crate::harness::active() && wp == 0 => return 1,
                WM_ERASEBKGND => return 1,
                WM_SIZE if wp != SIZE_MINIMIZED as usize => {
                    fit_video(v, VIDEO.load(Ordering::Relaxed));
                    tick!(resize_events);
                    lp = (v.size[0] | v.size[1] << 16) as isize;
                }
                WM_SIZING if SAVED.get().is_none() => {
                    let r = &mut *(lp as *mut RECT);
                    let (_, x, y) = chrome(hwnd);
                    let (a, b) = ratio(v.size);
                    let e = wp as u32;
                    let k = if matches!(e, WMSZ_TOP | WMSZ_BOTTOM) {
                        (r.bottom - r.top - y) / b
                    } else {
                        (r.right - r.left - x) / a
                    }
                    .max((320 / a).max(1));
                    if matches!(e, WMSZ_LEFT | WMSZ_TOPLEFT | WMSZ_BOTTOMLEFT) {
                        r.left = r.right - x - k * a
                    } else {
                        r.right = r.left + x + k * a
                    }
                    if matches!(e, WMSZ_TOP | WMSZ_TOPLEFT | WMSZ_TOPRIGHT) {
                        r.top = r.bottom - y - k * b
                    } else {
                        r.bottom = r.top + y + k * b
                    }
                    return 1;
                }
                WM_MOUSEMOVE..=WM_MBUTTONDBLCLK | WM_XBUTTONDOWN..=WM_XBUTTONDBLCLK => {
                    let p = project(
                        v,
                        POINT {
                            x: lp as i16 as _,
                            y: (lp >> 16) as i16 as _,
                        },
                        bounds(v),
                        true,
                    );
                    lp = (p.x as u16 as u32 | (p.y as u32) << 16) as _;
                }
                _ => {}
            }
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}
#[test]
fn mapping() {
    for size in [[800, 600], [1280, 720]] {
        let v = View { size, hwnd: 0 };
        let r = fit(size, 1920, 1080);
        assert_eq!(
            (r.right - r.left) * size[1] as i32,
            (r.bottom - r.top) * size[0] as i32
        );
        for x in 0..size[0] as i32 {
            let p = POINT {
                x,
                y: x % size[1] as i32,
            };
            let q = project(v, project(v, p, r, false), r, true);
            assert_eq!((q.x, q.y), (p.x, p.y))
        }
        assert!(
            project(
                v,
                POINT {
                    x: r.left - 1,
                    y: 0
                },
                r,
                true
            )
            .x < 0
        );
    }
}
