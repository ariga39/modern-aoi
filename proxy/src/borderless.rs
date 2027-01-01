use std::{cell::Cell, ptr::null_mut};
use windows_sys::Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::*};
#[derive(Clone, Copy)]
pub(super) struct Saved {
    style: i32,
    placement: WINDOWPLACEMENT,
}
// SetWindowSubclass and fullscreen transitions run on the root window thread.
thread_local! {
    pub(super) static SAVED: Cell<Option<Saved>> = const { Cell::new(None) };
}
pub(super) const FLAGS: u32 = SWP_NOACTIVATE | SWP_NOZORDER | SWP_FRAMECHANGED;
pub(super) fn monitor(hwnd: HWND) -> Option<MONITORINFO> {
    let mut m = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as _,
        ..Default::default()
    };
    unsafe {
        (GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut m) != 0)
            .then_some(m)
    }
}
pub fn fullscreen(hwnd: HWND, on: bool) -> bool {
    unsafe {
        let saved = SAVED.get();
        if on == saved.is_some() {
            return true;
        }
        if let Some(mut s) = saved {
            // Startup can precede the game's first ShowWindow.
            if s.placement.showCmd == SW_HIDE as u32 && IsWindowVisible(hwnd) != 0 {
                s.style |= WS_VISIBLE as i32;
                s.placement.showCmd = SW_SHOWNOACTIVATE as _;
            }
            SAVED.set(None);
            SetWindowLongW(hwnd, GWL_STYLE, s.style);
            SetWindowPos(
                hwnd,
                null_mut(),
                0,
                0,
                0,
                0,
                FLAGS | SWP_NOMOVE | SWP_NOSIZE,
            );
            return SetWindowPlacement(hwnd, &s.placement) != 0;
        }
        let Some(m) = monitor(hwnd) else { return false };
        let r = m.rcMonitor;
        let mut placement = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as _,
            ..Default::default()
        };
        if GetWindowPlacement(hwnd, &mut placement) == 0 {
            return false;
        }
        let style = GetWindowLongW(hwnd, GWL_STYLE);
        if style as u32 & WS_VISIBLE == 0 {
            placement.showCmd = SW_HIDE as _;
        }
        SAVED.set(Some(Saved { style, placement }));
        SetWindowLongW(
            hwnd,
            GWL_STYLE,
            ((style as u32 & !(WS_OVERLAPPEDWINDOW | WS_MAXIMIZE)) | WS_POPUP) as _,
        );
        if SetWindowPos(
            hwnd,
            null_mut(),
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            FLAGS,
        ) == 0
        {
            fullscreen(hwnd, false);
            return false;
        }
        true
    }
}
pub(super) fn alt_enter(wp: usize, lp: isize, current: bool) -> Option<bool> {
    (wp == 13 && lp & (1 << 29) != 0).then_some(if lp & (1 << 30) == 0 {
        !current
    } else {
        current
    })
}
