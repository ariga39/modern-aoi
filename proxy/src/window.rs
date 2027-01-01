use crate::present::Viewport;
use std::{cell::Cell, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

#[path = "borderless.rs"]
mod borderless;
pub use borderless::fullscreen;
use borderless::{FLAGS, SAVED, alt_enter, monitor};
thread_local! { static STARTUP: Cell<Option<(HWND,i32,i32)>> = const { Cell::new(None) }; }
#[test]
fn toggle_once() {
    assert_eq!(alt_enter(13, 0, false), None);
    assert_eq!(alt_enter(13, 1 << 29, false), Some(true));
    assert_eq!(alt_enter(13, 3 << 29, true), Some(true));
    assert_eq!(alt_enter(13, 1 << 29, true), Some(false));
}
fn chrome(hwnd: HWND) -> (RECT, i32, i32) {
    let mut c = RECT::default();
    let mut r = RECT::default();
    unsafe {
        GetClientRect(hwnd, &mut c);
        GetWindowRect(hwnd, &mut r);
    }
    (r, r.right - r.left - c.right, r.bottom - r.top - c.bottom)
}
unsafe extern "system" fn proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        match msg {
            // Presentation owns both the frame and the letterbox bars.
            WM_ERASEBKGND => return 1,
            WM_ENTERSIZEMOVE => STARTUP.set(None),
            WM_SYSKEYDOWN => {
                if let Some(on) = alt_enter(wp, lp, SAVED.get().is_some()) {
                    STARTUP.set(None);
                    fullscreen(hwnd, on);
                    return 0;
                }
            }
            WM_NCDESTROY => {
                SAVED.set(None);
                RemoveWindowSubclass(hwnd, Some(proc), id);
            }
            // AGS overwrites cx/cy with the startup size. Preserve the incoming request.
            WM_WINDOWPOSCHANGING if IsIconic(hwnd) == 0 => {
                let pos = lp as *mut WINDOWPOS;
                let requested = ((*pos).cx, (*pos).cy);
                let result = DefSubclassProc(hwnd, msg, wp, lp);
                if (*pos).flags & SWP_NOSIZE == 0 {
                    ((*pos).cx, (*pos).cy) = requested;
                }
                return result;
            }
            WM_GETMINMAXINFO if SAVED.get().is_none() => {
                let result = DefSubclassProc(hwnd, msg, wp, lp);
                let (_, x, y) = chrome(hwnd);
                (*(lp as *mut MINMAXINFO)).ptMinTrackSize = POINT {
                    x: 320 + x,
                    y: 240 + y,
                };
                return result;
            }
            WM_SIZING if SAVED.get().is_none() => {
                let r = &mut *(lp as *mut RECT);
                let (_, x, y) = chrome(hwnd);
                let edge = wp as u32;
                let k = if matches!(edge, WMSZ_TOP | WMSZ_BOTTOM) {
                    (r.bottom - r.top - y) / 3
                } else {
                    (r.right - r.left - x) / 4
                }
                .max(80);
                if matches!(edge, WMSZ_LEFT | WMSZ_TOPLEFT | WMSZ_BOTTOMLEFT) {
                    r.left = r.right - x - 4 * k
                } else {
                    r.right = r.left + x + 4 * k
                }
                if matches!(edge, WMSZ_TOP | WMSZ_TOPLEFT | WMSZ_TOPRIGHT) {
                    r.top = r.bottom - y - 3 * k
                } else {
                    r.bottom = r.top + y + 3 * k
                }
                return 1;
            }
            WM_SIZE => {
                crate::diag::window(hwnd);
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
            _ => {}
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}
pub fn detach(hwnd: HWND) {
    STARTUP.set(None);
    unsafe {
        fullscreen(hwnd, false);
        RemoveWindowSubclass(hwnd, Some(proc), 1);
    }
}
pub fn attach(hwnd: HWND, w: i32, h: i32) {
    unsafe {
        let Some(m) = monitor(hwnd) else { return };
        if SetWindowSubclass(hwnd, Some(proc), 1, 0) == 0 {
            return;
        }
        STARTUP.set(Some((hwnd, w, h)));
        initial_size(hwnd, w, h, m.rcWork);
        if std::env::var("MODERN_AOI_FULLSCREEN").as_deref() == Ok("1") {
            fullscreen(hwnd, true);
        }
    }
}

// Green's saved mode resizes the root after ADM_Start. Reconcile once when
// AGS starts polling the visible window, before projecting the first point.
pub fn settle(hwnd: HWND) {
    if let Some((root, w, h)) = STARTUP.get()
        && hwnd == root
        && unsafe { IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 }
        && let Some(m) = monitor(hwnd)
    {
        STARTUP.set(None);
        let on = std::env::var("MODERN_AOI_FULLSCREEN").as_deref() == Ok("1");
        if SAVED.get().is_some() {
            // Avoid flashing the restored window on an intact fullscreen launch.
            let r = m.rcMonitor;
            if on
                && Viewport::client(hwnd).is_some_and(|(_, size)| {
                    size == ((r.right - r.left) as u32, (r.bottom - r.top) as u32)
                })
            {
                crate::diag::window(hwnd);
                return;
            }
            fullscreen(hwnd, false);
        }
        initial_size(hwnd, w, h, m.rcWork);
        if on {
            fullscreen(hwnd, true);
        }
        crate::diag::window(hwnd);
    }
}

fn initial_size(hwnd: HWND, w: i32, h: i32, work: RECT) {
    unsafe {
        let style = GetWindowLongW(hwnd, GWL_STYLE);
        SetWindowLongW(hwnd, GWL_STYLE, style | WS_THICKFRAME as i32);
        for _ in 0..2 {
            let (r, x, y) = chrome(hwnd);
            let v = Viewport::fit(
                (work.right - work.left - x).min(w * 2),
                (work.bottom - work.top - y).min(h * 2),
            );
            let width = v.w + x;
            let height = v.h + y;
            SetWindowPos(
                hwnd,
                null_mut(),
                r.left.clamp(work.left, (work.right - width).max(work.left)),
                r.top.clamp(work.top, (work.bottom - height).max(work.top)),
                width,
                height,
                FLAGS,
            );
        }
    }
}
