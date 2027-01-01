use crate::canvas::*;
use std::sync::Mutex;
use windows_sys::Win32::UI::WindowsAndMessaging::SetProcessDPIAware;

pub(crate) static MAIN: Mutex<Option<Canvas>> = Mutex::new(None);
#[unsafe(no_mangle)]
unsafe extern "system" fn hd_fullscreen(s: S, w: i32, h: i32) -> i32 {
    if s.is_null() {
        return 0;
    }
    let hwnd = unsafe { (*s).hwnd };
    if hwnd == 0 {
        return 0;
    }
    crate::diag::count(if w > 0 && h > 0 {
        "adm_full_on"
    } else {
        "adm_full_off"
    });
    i32::from(crate::window::fullscreen(hwnd as _, w > 0 && h > 0))
}
type S = *mut Screen;
type R = *const Rect;
type C = *const Cell;
#[link(name = "adm_backup", kind = "raw-dylib")]
unsafe extern "system" {
    #[link_ordinal(3)]
    fn start(mode: usize, hwnd: usize, vw: i32, vh: i32, w: i32, h: i32) -> S;
    #[link_ordinal(4)]
    fn end(s: S);
    #[link_ordinal(8)]
    fn zoom(s: S, x: i32, y: i32) -> i32;
    #[link_ordinal(14)]
    fn finish(s: S);
    #[link_ordinal(15)]
    fn adjust(s: S, x: i32, y: i32, w: i32, h: i32, u: i32, v: i32);
    #[link_ordinal(16)]
    fn refresh(s: S, dc: usize, r: R);
    #[link_ordinal(17)]
    fn clear(s: S, r: R, color: u32);
    #[link_ordinal(18)]
    fn display(s: S, x: i32, y: i32, c: C, r: R, flags: u32) -> i32;
    #[link_ordinal(19)]
    fn display2(s: S, x: i32, y: i32, c: C, r: R, flags: u32, level: i32, tint: u32) -> i32;
    #[cfg(adm40)]
    #[link_ordinal(68)]
    fn display3(
        s: S,
        x: i32,
        y: i32,
        c: C,
        r: R,
        flags: u32,
        level: i32,
        tint: u32,
        alpha: i32,
    ) -> i32;
    #[link_ordinal(20)]
    fn move_rect(s: S, x: i32, y: i32, r: R) -> i32;
    #[link_ordinal(21)]
    fn view(s: S, x: i32, y: i32, r: R) -> i32;
    #[link_ordinal(22)]
    fn blend(s: S, x: i32, y: i32, r: R, level: i32) -> i32;
    #[link_ordinal(26)]
    fn built(s: S, x: i32, y: i32, src: S, r: R) -> i32;
    #[link_ordinal(30)]
    fn copy_cell(cell: C, x: i32, y: i32, src: C, r: R, flags: u32) -> i32;
    #[link_ordinal(31)]
    fn clear_cell(cell: C, r: R, color: u32) -> i32;
    #[link_ordinal(39)]
    fn line_cell(cell: C, x: i32, y: i32, x2: i32, y2: i32, color: u32) -> i32;
    #[link_ordinal(40)]
    fn roll_cell(cell: C, x: i32, y: i32, sx: i32, sy: i32, radius: i32, angle: i32) -> i32;
    #[link_ordinal(41)]
    fn zoom_cell(cell: C, dst: R, src: R) -> i32;
    #[link_ordinal(63)]
    fn mouse(s: S, x: *mut i32, y: *mut i32) -> i32;
}

// Both ADM versions return nonzero on success. The first argument is
// the destination even for CopyCell. Never invalidate the source label.
unsafe fn after_write(cell: C, result: i32) -> i32 {
    if result != 0
        && !cell.is_null()
        && let Some(canvas) = MAIN.lock().unwrap_or_else(|e| e.into_inner()).as_mut()
    {
        canvas.invalidate_cell(unsafe { (*cell).bits });
    }
    result
}

#[unsafe(no_mangle)]
unsafe extern "system" fn hd_copy_cell(cell: C, x: i32, y: i32, src: C, r: R, flags: u32) -> i32 {
    crate::diag::count("copy_cell_calls");
    unsafe { after_write(cell, copy_cell(cell, x, y, src, r, flags)) }
}

#[unsafe(no_mangle)]
unsafe extern "system" fn hd_clear_cell(cell: C, r: R, color: u32) -> i32 {
    crate::diag::count("clear_cell_calls");
    unsafe { after_write(cell, clear_cell(cell, r, color)) }
}

#[unsafe(no_mangle)]
unsafe extern "system" fn hd_line_cell(
    cell: C,
    x: i32,
    y: i32,
    x2: i32,
    y2: i32,
    color: u32,
) -> i32 {
    crate::diag::count("line_cell_calls");
    unsafe { after_write(cell, line_cell(cell, x, y, x2, y2, color)) }
}

#[unsafe(no_mangle)]
unsafe extern "system" fn hd_roll_cell(
    cell: C,
    x: i32,
    y: i32,
    sx: i32,
    sy: i32,
    radius: i32,
    angle: i32,
) -> i32 {
    crate::diag::count("roll_cell_calls");
    unsafe { after_write(cell, roll_cell(cell, x, y, sx, sy, radius, angle)) }
}

#[unsafe(no_mangle)]
unsafe extern "system" fn hd_zoom_cell(cell: C, dst: R, src: R) -> i32 {
    crate::diag::count("zoom_cell_calls");
    unsafe { after_write(cell, zoom_cell(cell, dst, src)) }
}

#[unsafe(no_mangle)]
unsafe extern "system" fn hd_start(
    mode: usize,
    hwnd: usize,
    vw: i32,
    vh: i32,
    w: i32,
    h: i32,
) -> S {
    crate::diag::count("hd_start_calls");
    unsafe {
        crate::trace(format_args!("start {mode:x} view={vw}x{vh} canvas={w}x{h}"));
        let dir = std::env::var_os("MODERN_AOI_HD_DIR").filter(|_| mode & 0xffffff == 0);
        if dir.is_some() {
            crate::trace(format_args!("pack={dir:?}"));
            SetProcessDPIAware();
        }
        let s = start(mode, hwnd, vw, vh, w, h);
        if let Some(dir) = dir
            && !s.is_null()
            && let Some(canvas) = Canvas::new(s as usize, *s, dir.into())
        {
            *MAIN.lock().unwrap_or_else(|e| e.into_inner()) = Some(canvas);
            crate::input::attach(hwnd);
            crate::text::fix_title(hwnd as _);
            if hwnd != 0 && vw > 0 && vh > 0 {
                crate::input::resize(hwnd as _, vw, vh)
            }
        }
        s
    }
}

#[unsafe(no_mangle)]
unsafe extern "system" fn hd_end(s: S) {
    crate::diag::count("hd_end_calls");
    let mut guard = MAIN.lock().unwrap_or_else(|e| e.into_inner());
    if guard.as_ref().is_some_and(|c| c.handle == s as usize) {
        let canvas = guard.take();
        drop(guard);
        drop(canvas);
        unsafe { crate::input::detach() }
    } else {
        drop(guard);
    }
    crate::diag::flush(true);
    unsafe { end(s) }
}

// Only the root Screen owns a window. Keep ADM's batching and dirty-rect
// bookkeeping, but suppress its internal 1x blits during intercepted calls.
// RefreshScreen immediately returns when the HWND field is zero.
unsafe fn dispatch<T>(
    s: S,
    call: impl FnOnce() -> T,
    hd: impl FnOnce(&mut Canvas, Screen, &mut dyn FnMut() -> T) -> T,
) -> T {
    if let Ok(mut guard) = MAIN.try_lock()
        && let Some(canvas) = guard.as_mut()
        && canvas.handle == s as usize
    {
        unsafe {
            let before = *s;
            let mut once = Some(call);
            return hd(canvas, before, &mut || {
                (*s).hwnd = 0;
                let result = once.take().unwrap()();
                (*s).hwnd = before.hwnd;
                result
            });
        }
    }
    call()
}

#[unsafe(no_mangle)]
unsafe extern "system" fn hd_adjust(s: S, x: i32, y: i32, w: i32, h: i32, u: i32, v: i32) {
    crate::diag::count("hd_adjust_calls");
    unsafe {
        let mut resize = 0;
        dispatch(
            s,
            || adjust(s, x, y, w, h, u, v),
            |canvas, before, call| {
                call();
                resize = before.hwnd;
                if before.immediate != 0 {
                    canvas.present(*s, 0, None)
                }
            },
        );
        if resize != 0 && w > 0 && h > 0 {
            crate::input::resize(resize as _, w, h)
        }
    }
}

#[unsafe(no_mangle)]
unsafe extern "system" fn hd_refresh(s: S, dc: usize, r: R) {
    crate::diag::count("hd_refresh_calls");
    unsafe {
        dispatch(
            s,
            || refresh(s, dc, r),
            |c, before, _| c.present(before, dc, r.as_ref().copied()),
        )
    }
}
#[unsafe(no_mangle)]
unsafe extern "system" fn hd_finish(s: S) {
    crate::diag::count("hd_finish_calls");
    unsafe {
        dispatch(
            s,
            || finish(s),
            |c, before, call| {
                call();
                if before.dirty > 0 {
                    c.present(before, 0, Some(before.damage))
                }
            },
        )
    }
}

#[unsafe(no_mangle)]
unsafe extern "system" fn hd_display(s: S, x: i32, y: i32, cell: C, r: R, flags: u32) -> i32 {
    crate::diag::count("hd_display_calls");
    if s.is_null() || cell.is_null() {
        return 0;
    }
    unsafe {
        dispatch(
            s,
            || display(s, x, y, cell, r, flags),
            |c, before, call| {
                let result = c.draw(
                    before,
                    Draw {
                        x,
                        y,
                        cell: &*cell,
                        src: r.as_ref().copied(),
                        flags,
                        alpha: None,
                        level: 16,
                        tint: 0,
                    },
                    call,
                );
                if before.immediate != 0 {
                    c.present(before, 0, None)
                }
                result
            },
        )
    }
}
#[unsafe(no_mangle)]
unsafe extern "system" fn hd_display2(
    s: S,
    x: i32,
    y: i32,
    cell: C,
    r: R,
    flags: u32,
    level: i32,
    tint: u32,
) -> i32 {
    crate::diag::count("hd_display2_calls");
    unsafe {
        draw_effect(s, x, y, cell, r, flags, level, tint, None, || {
            display2(s, x, y, cell, r, flags, level, tint)
        })
    }
}

#[cfg(adm40)]
#[unsafe(no_mangle)]
unsafe extern "system" fn hd_display3(
    s: S,
    x: i32,
    y: i32,
    cell: C,
    r: R,
    flags: u32,
    level: i32,
    tint: u32,
    alpha: i32,
) -> i32 {
    crate::diag::count("hd_display3_calls");
    unsafe {
        draw_effect(s, x, y, cell, r, flags, level, tint, Some(alpha), || {
            display3(s, x, y, cell, r, flags, level, tint, alpha)
        })
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_effect(
    s: S,
    x: i32,
    y: i32,
    cell: C,
    r: R,
    flags: u32,
    level: i32,
    tint: u32,
    alpha: Option<i32>,
    call: impl FnOnce() -> i32,
) -> i32 {
    if s.is_null() || cell.is_null() {
        return 0;
    }
    unsafe {
        dispatch(s, call, |c, before, call| {
            let result = c.draw(
                before,
                Draw {
                    x,
                    y,
                    cell: &*cell,
                    src: r.as_ref().copied(),
                    flags,
                    alpha,
                    level,
                    tint,
                },
                call,
            );
            if before.immediate != 0 {
                c.present(before, 0, None)
            }
            result
        })
    }
}

#[unsafe(no_mangle)]
unsafe extern "system" fn hd_clear(s: S, r: R, color: u32) {
    crate::diag::count("hd_clear_calls");
    unsafe {
        dispatch(
            s,
            || clear(s, r, color),
            |c, before, call| {
                call();
                let area = r
                    .as_ref()
                    .copied()
                    .unwrap_or(before.clip)
                    .intersect(before.clip);
                c.sync(before, area, true);
                if before.immediate != 0 {
                    c.present(before, 0, Some(area))
                }
            },
        )
    }
}
#[unsafe(no_mangle)]
unsafe extern "system" fn hd_view(s: S, x: i32, y: i32, r: R) -> i32 {
    crate::diag::count("hd_view_calls");
    unsafe {
        dispatch(
            s,
            || view(s, x, y, r),
            |c, mut before, call| {
                let result = call();
                if result != 0
                    && let Some(area) = r.as_ref()
                {
                    before.sx += area.l - x;
                    before.sy += area.t - y;
                    c.present(before, 0, Some(*area))
                }
                result
            },
        )
    }
}
#[unsafe(no_mangle)]
unsafe extern "system" fn hd_zoom(s: S, x: i32, y: i32) -> i32 {
    crate::diag::count("hd_zoom_calls");
    unsafe {
        dispatch(
            s,
            || zoom(s, x, y),
            |c, _, call| {
                let result = call();
                c.present(*s, 0, None);
                result
            },
        )
    }
}
#[unsafe(no_mangle)]
unsafe extern "system" fn hd_move(s: S, x: i32, y: i32, r: R) -> i32 {
    crate::diag::count("hd_move_calls");
    unsafe {
        dispatch(
            s,
            || move_rect(s, x, y, r),
            |c, before, call| {
                let Some(src) = r.as_ref() else { return call() };
                let result = c.transfer(before, x, y, *src, call);
                if before.immediate != 0 {
                    c.present(before, 0, None)
                }
                result
            },
        )
    }
}
#[unsafe(no_mangle)]
unsafe extern "system" fn hd_blend(s: S, x: i32, y: i32, r: R, level: i32) -> i32 {
    crate::diag::count("hd_blend_calls");
    unsafe {
        dispatch(
            s,
            || blend(s, x, y, r, level),
            |c, before, call| {
                let result = call();
                if before.immediate != 0 {
                    c.present(before, 0, None)
                }
                result
            },
        )
    }
}
#[unsafe(no_mangle)]
unsafe extern "system" fn hd_built(s: S, x: i32, y: i32, src: S, r: R) -> i32 {
    crate::diag::count("hd_built_calls");
    if s.is_null() || src.is_null() || r.is_null() {
        return 0;
    }
    unsafe {
        dispatch(
            s,
            || built(s, x, y, src, r),
            |c, before, call| {
                let source = *r;
                let Some(area) = source.at(x, y) else {
                    return 0;
                };
                let result = call();
                if result != 0 {
                    c.sync(before, area, true);
                    if !c.replace_background(before, area, *src, source) {
                        crate::diag::count("built_miss");
                    }
                }
                if before.immediate != 0 {
                    c.present(before, 0, Some(area))
                }
                result
            },
        )
    }
}
#[unsafe(no_mangle)]
unsafe extern "system" fn hd_mouse(s: S, x: *mut i32, y: *mut i32) -> i32 {
    crate::diag::count("hd_mouse_calls");
    if s.is_null() || x.is_null() || y.is_null() {
        return 0;
    }
    unsafe {
        if let Ok(guard) = MAIN.try_lock()
            && guard.as_ref().is_some_and(|c| c.handle == s as usize)
        {
            drop(guard);
            return crate::input::get_mouse(*s, x, y);
        }
        mouse(s, x, y)
    }
}
