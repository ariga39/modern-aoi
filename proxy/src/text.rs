use crate::rich::{Line, raster};
use crate::{canvas::*, hooks::MAIN};
use aoi_assets::hd::{self, Rgba, RgbaImage};
use encoding_rs::SHIFT_JIS;
use std::{ffi::CStr, slice};
use windows_sys::Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::*};

// Capture the original translucent panel before SetFontCell replaces its
// bit-15 pixels with opaque Japanese ink. The HD label owns opacity thereafter.
fn label_alpha(p: u16, key: u32) -> u8 {
    if (p & 0x7fff) as u32 == key {
        0
    } else if p & 0x8000 != 0 {
        128
    } else {
        255
    }
}

#[test]
fn translucent_label_background() {
    assert_eq!(label_alpha(0x8000, 0x3fef), 128);
    assert_eq!(label_alpha(0xbfef, 0x3fef), 0);
    assert_eq!(label_alpha(0x7fff, 0x3fef), 255);
}

pub struct Label {
    pub stamp: String,
    pub image: RgbaImage,
    line: Option<(Rect, String, RgbaImage)>,
}

fn wide_dialog(bytes: &[u8]) -> Option<Vec<u16>> {
    let decoded = SHIFT_JIS.decode_without_bom_handling_and_without_replacement(bytes)?;
    Some(decoded.encode_utf16().chain([0]).collect())
}

#[test]
fn dialog_encoding() {
    let prompt = "ゲームを終了しますか？";
    assert_eq!(
        wide_dialog(&SHIFT_JIS.encode(prompt).0).unwrap(),
        prompt.encode_utf16().chain([0]).collect::<Vec<_>>()
    );
    assert!(wide_dialog(&[0x81]).is_none());
}

pub unsafe extern "system" fn message(
    hwnd: HWND,
    text: *const u8,
    title: *const u8,
    flags: u32,
) -> i32 {
    unsafe {
        if !text.is_null()
            && !title.is_null()
            && let Some(body) = wide_dialog(CStr::from_ptr(text.cast()).to_bytes())
            && let Some(caption) = wide_dialog(CStr::from_ptr(title.cast()).to_bytes())
        {
            crate::diag::count("dialog_cp932");
            return MessageBoxW(hwnd, body.as_ptr(), caption.as_ptr(), flags);
        }
        MessageBoxA(hwnd, text, title, flags)
    }
}

pub unsafe fn fix_title(hwnd: HWND) {
    if hwnd.is_null() {
        return;
    }
    unsafe {
        let mut raw = [0; 256];
        let n = GetWindowTextA(hwnd, raw.as_mut_ptr(), raw.len() as i32);
        let bytes = &raw[..n as usize];
        let (title, _, invalid) = SHIFT_JIS.decode(bytes);
        if !invalid
            && !bytes.is_ascii()
            && SHIFT_JIS.encode(&title).0.as_ref() == bytes
            && crate::input::known_title(&title)
        {
            let wide: Vec<_> = title.encode_utf16().chain([0]).collect();
            SetWindowTextW(hwnd, wide.as_ptr());
        }
        let mut w = [0; 256];
        let n = GetWindowTextW(hwnd, w.as_mut_ptr(), 256);
        crate::trace(format_args!(
            "title={}",
            String::from_utf16_lossy(&w[..n as usize])
        ));
    }
}

pub unsafe extern "system" fn create_font(
    h: i32,
    w: i32,
    e: i32,
    o: i32,
    weight: i32,
    i: u32,
    u: u32,
    s: u32,
    charset: u32,
    op: u32,
    cp: u32,
    q: u32,
    p: u32,
    face: *const u8,
) -> HFONT {
    crate::diag::count("create_font_calls");
    unsafe {
        if charset == 128 && !face.is_null() {
            let name = SHIFT_JIS.decode(CStr::from_ptr(face.cast()).to_bytes()).0;
            let wide: Vec<_> = name.encode_utf16().chain([0]).collect();
            return CreateFontW(
                h,
                w,
                e,
                o,
                weight,
                i,
                u,
                s,
                charset,
                op,
                cp,
                q,
                p,
                wide.as_ptr(),
            );
        }
        CreateFontA(h, w, e, o, weight, i, u, s, charset, op, cp, q, p, face)
    }
}

#[unsafe(naked)]
pub unsafe extern "system" fn ext_text() {
    core::arch::naked_asm!("push ebp","push dword ptr [esp+4]","jmp {}",sym ext_call)
}
unsafe extern "system" fn ext_call(
    frame: usize,
    caller: usize,
    dc: HDC,
    x: i32,
    y: i32,
    options: u32,
    r: *const RECT,
    buf: *const u8,
    n: u32,
    dx: *const i32,
) -> i32 {
    crate::diag::count("ext_text_calls");
    unsafe {
        let native = || ExtTextOutA(dc, x, y, options, r, buf, n, dx);
        let skip = |reason| {
            crate::diag::count("ext_text_skipped");
            crate::diag::count(reason);
            native()
        };
        if options & !(ETO_CLIPPED | ETO_OPAQUE) != 0 {
            return skip("skip_options");
        }
        if buf.is_null() || n == 0 || n > 8192 {
            return skip("skip_empty");
        }
        screen_text(
            dc,
            (x, y),
            r,
            Mode::Ext(options, dx),
            slice::from_raw_parts(buf, n as usize),
            crate::dragon::draw(frame, caller, buf as usize),
            native,
        )
    }
}

pub unsafe extern "system" fn draw_text(
    dc: HDC,
    buf: *mut u8,
    n: i32,
    r: *mut RECT,
    flags: u32,
    params: *mut DRAWTEXTPARAMS,
) -> i32 {
    crate::diag::count("draw_text_ex_calls");
    unsafe {
        let native = || DrawTextExA(dc, buf, n, r, flags, params);
        if r.is_null() || buf.is_null() || n <= 0 || !supported(flags) || !params.is_null() {
            return native();
        }
        let bytes = slice::from_raw_parts(buf, n as usize);
        screen_text(
            dc,
            ((*r).left, (*r).top),
            r,
            Mode::Draw(flags),
            bytes,
            None,
            native,
        )
    }
}

fn supported(flags: u32) -> bool {
    flags
        & !(DT_CENTER
            | DT_RIGHT
            | DT_VCENTER
            | DT_SINGLELINE
            | DT_WORDBREAK
            | DT_NOPREFIX
            | DT_NOCLIP)
        == 0
        && flags & 3 != 3
}
enum Mode {
    Ext(u32, *const i32),
    Draw(u32),
}
fn advances(bytes: &[u8], dx: &[i32]) -> Option<Vec<i32>> {
    if bytes.len() != dx.len() {
        return None;
    }
    let mut result = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let n = if matches!(bytes[i],0x81..=0x9f|0xe0..=0xfc) {
            2
        } else {
            1
        };
        let step = dx
            .get(i..i + n)?
            .iter()
            .try_fold(0i32, |s, v| s.checked_add(*v))?;
        if !(-8192..=8192).contains(&step) {
            return None;
        }
        result.push(step);
        i += n;
    }
    Some(result)
}
fn areas(measured: Rect, bounds: Rect, r: Option<Rect>, options: u32) -> (Rect, Option<Rect>) {
    let clip = r
        .filter(|_| options & ETO_CLIPPED != 0)
        .unwrap_or(measured)
        .intersect(bounds);
    let fill = r
        .filter(|_| options & ETO_OPAQUE != 0)
        .map(|v| v.intersect(bounds))
        .filter(|v| !v.empty());
    (clip, fill)
}
#[test]
fn measured_modes() {
    assert_eq!(
        advances(&[65, 0xb1, 0x82, 0xa0], &[5, 6, 7, 8]),
        Some(vec![5, 6, 15])
    );
    assert!(advances(&[0x82], &[5]).is_none());
    let screen = Rect::new(0, 0, 100, 80);
    let measured = Rect::new(20, 4, 90, 30);
    let r = Some(Rect::new(1, 2, 40, 50));
    assert_eq!(areas(measured, screen, None, 0).0.r, 100);
    let (a, fill) = areas(measured, screen, r, ETO_OPAQUE);
    assert_eq!((a.l, fill.unwrap().l), (20, 1));
    assert_eq!(areas(measured, screen, r, ETO_CLIPPED).0.r, 41);
    assert!(supported(DT_CENTER | DT_SINGLELINE | DT_VCENTER));
    for f in [DT_CALCRECT, DT_MODIFYSTRING, DT_EDITCONTROL] {
        assert!(!supported(f))
    }
}
unsafe fn screen_text(
    dc: HDC,
    (x, y): (i32, i32),
    r: *const RECT,
    mode: Mode,
    bytes: &[u8],
    origin: Option<crate::dragon::Origin>,
    native: impl Fn() -> i32,
) -> i32 {
    unsafe {
        let skip = |reason| {
            crate::diag::count("ext_text_skipped");
            crate::diag::count(reason);
            native()
        };
        let Ok(mut guard) = MAIN.try_lock() else {
            return skip("skip_busy");
        };
        let Some(c) = guard.as_mut() else {
            return skip("skip_inactive");
        };
        let s = *(c.handle as *const Screen);
        if s.dc != dc as usize {
            // AGS 3 builds individual glyphs in a private 1-bpp scratch DC.
            // The assembled CP932 line is handled at the Cell boundary.
            crate::diag::count("scratch_dc_calls");
            return native();
        }
        let rect = r.as_ref().map(|r| Rect {
            l: r.left,
            t: r.top,
            r: r.right,
            b: r.bottom,
        });
        if !(-32768..=32767).contains(&x) || !(-32768..=32767).contains(&y) || bytes.len() > 8192 {
            return native();
        }
        let Some(source) = SHIFT_JIS.decode_without_bom_handling_and_without_replacement(bytes)
        else {
            return native();
        };
        let mut steps = None;
        let mut layout = crate::rich::Layout::default();
        let (a, fill) = match mode {
            Mode::Ext(options, dx) => {
                let mut size = SIZE::default();
                let words: Vec<_> = source.encode_utf16().collect();
                if GetTextExtentPoint32W(dc, words.as_ptr(), words.len() as _, &mut size) == 0 {
                    return native();
                }
                let mut measured = Rect::new(x, y, size.cx, size.cy);
                if !dx.is_null() {
                    let Some(values) = advances(bytes, slice::from_raw_parts(dx, bytes.len()))
                    else {
                        return native();
                    };
                    let mut pos = x;
                    for (&advance, ch) in values.iter().zip(source.chars()) {
                        let mut one = SIZE::default();
                        let mut buf = [0; 2];
                        let units = ch.encode_utf16(&mut buf);
                        if GetTextExtentPoint32W(dc, units.as_ptr(), units.len() as _, &mut one)
                            == 0
                        {
                            return native();
                        }
                        measured.l = measured.l.min(pos);
                        measured.r = measured.r.max(pos + one.cx);
                        pos += advance;
                    }
                    steps = Some(values)
                }
                areas(measured, s.bounds(), rect, options)
            }
            Mode::Draw(flags) => {
                let Some(box_rect) = rect else {
                    return native();
                };
                if box_rect.empty()
                    || box_rect.r > 32767
                    || box_rect.b > 32767
                    || flags & DT_NOPREFIX == 0 && source.contains('&')
                {
                    return native();
                }
                layout.flags = Some(flags);
                layout.bounds = rect;
                (
                    if flags & DT_NOCLIP != 0 {
                        s.bounds()
                    } else {
                        box_rect.intersect(s.bounds())
                    },
                    None,
                )
            }
        };
        if a.empty() {
            return skip("skip_empty_clip");
        }
        let mut font = LOGFONTW::default();
        if GetObjectW(
            GetCurrentObject(dc, OBJ_FONT as _),
            size_of::<LOGFONTW>() as _,
            (&mut font as *mut LOGFONTW).cast(),
        ) == 0
        {
            return skip("skip_font");
        }
        let key = origin.as_ref().map_or("", |o| o.key.as_str());
        // Split runs and runtime substitutions can differ from the pool field.
        // Never apply a whole-field translation to a fragment.
        if c.translations.contextual
            && let Some(o) = &origin
            && o.source != source
            && Line::parse(&o.source).is_none_or(|v| v.plain != source)
        {
            SEQUENCE.with_borrow_mut(|s| s.interrupt(key));
            crate::diag::count("translation_stale_source");
            crate::diag::contextual("screen", x, y, a, &source, &source, key);
            return skip("skip_source_mismatch");
        }
        let Some((line, hit)) = translate(&source, &c.translations, key) else {
            crate::diag::contextual("screen", x, y, a, &source, &source, key);
            return skip("unsupported_markup");
        };
        let color = GetTextColor(dc).swap_bytes() >> 8;
        if !hit {
            layout.advances = steps.as_deref()
        }
        let Some(mask) = crate::rich::raster_layout(a, (x, y), font, &c.face, &line, color, layout)
        else {
            return skip("skip_raster");
        };
        crate::diag::count(if hit {
            "translation_hits"
        } else {
            "translation_misses"
        });
        crate::diag::contextual("screen", x, y, a, &source, &line.plain, key);
        c.sync(s, a, false);
        let ok = native();
        if ok == 0 {
            return ok;
        }
        GdiFlush();
        if let Some(fill) = fill {
            let bg = 0xff000000 | (GetBkColor(dc).swap_bytes() >> 8);
            for v in fill.t..fill.b {
                for u in fill.l..fill.r {
                    let idx = v as usize * c.width + u as usize;
                    c.native[idx] = c.pixel(s, idx);
                    let j = 4 * v as usize * c.width + 2 * u as usize;
                    for k in [j, j + 2 * c.width] {
                        c.hd[k..k + 2].fill(bg)
                    }
                }
            }
        }
        for v in a.t..a.b {
            for u in a.l..a.r {
                let idx = v as usize * c.width + u as usize;
                c.native[idx] = c.pixel(s, idx);
            }
        }
        for (i, pixel) in mask.pixels().enumerate() {
            let [rr, gg, bb, alpha] = pixel.0;
            let color = u32::from_be_bytes([0, rr, gg, bb]);
            if alpha == 0 {
                continue;
            }
            let stride = 2 * (a.r - a.l) as usize;
            let j = (2 * a.t as usize + i / stride) * 2 * c.width + 2 * a.l as usize + i % stride;
            c.hd[j] = 0xff000000 | mix(c.hd[j], color, alpha.into(), 255);
        }
        ok
    }
}

#[link(name = "adm_backup", kind = "raw-dylib")]
unsafe extern "system" {
    #[link_ordinal(37)]
    fn set_font(
        c: *mut Cell,
        r: *const Rect,
        face: *const u8,
        h: i32,
        w: i32,
        text: usize,
        color: u32,
        flags: u32,
    ) -> i32;
    #[link_ordinal(29)]
    fn delete_cell(c: *mut Cell);
}
#[unsafe(no_mangle)]
unsafe extern "system" fn hd_delete(cell: *mut Cell) {
    crate::diag::count("hd_delete_calls");
    if cell.is_null() {
        return;
    }
    unsafe {
        if let Ok(mut guard) = MAIN.try_lock()
            && let Some(c) = guard.as_mut()
        {
            c.invalidate_cell((*cell).bits);
        }
        delete_cell(cell);
    }
}
#[unsafe(no_mangle)]
unsafe extern "system" fn hd_font_cell(
    cell: *mut Cell,
    r: *const Rect,
    face: *const u8,
    h: i32,
    w: i32,
    text: usize,
    color: u32,
    flags: u32,
) -> i32 {
    crate::diag::count("set_font_cell_calls");
    unsafe {
        if cell.is_null() || text == 0 {
            return 0;
        }
        let native = || set_font(cell, r, face, h, w, text, color, flags);
        let Ok(mut guard) = MAIN.try_lock() else {
            return native();
        };
        let Some(canvas) = guard.as_mut() else {
            return native();
        };
        let c = &*cell;
        if c.format != 15 || c.bits == 0 || c.w <= 0 || c.h <= 0 || c.w > 4096 || c.h > 4096 {
            return native();
        }
        let bounds = Rect::new(0, 0, c.w, c.h);
        let a = r.as_ref().copied().unwrap_or(bounds).intersect(bounds);
        let packed = (text as u16).to_be_bytes();
        let bytes = if text > 65535 {
            CStr::from_ptr(text as *const i8).to_bytes()
        } else if text < 256 {
            &packed[1..]
        } else {
            &packed[..]
        };
        let run = SHIFT_JIS.decode(bytes).0;
        crate::diag::text("cell", a.l, a.t, a, &run, &run);
        let font = LOGFONTW {
            lfHeight: h,
            lfWeight: 400,
            lfItalic: u8::from(flags & 0x40 != 0),
            ..Default::default()
        };
        let rgb = hd::rgb555(color as u16);
        let small = c.w <= 640 && c.h <= 64;
        let line = if small {
            Line::parse(&run).map(|line| (line, false))
        } else {
            let origin = crate::glyph::active();
            let key = origin
                .as_ref()
                .filter(|o| o.source == run)
                .map_or("", |o| o.key.as_str());
            translate(&run, &canvas.translations, key)
        };
        let Some((line, hit)) = line else {
            return native();
        };
        let Some(mut mask) = raster(a, a.l, a.t, font, &canvas.face, &line, rgb) else {
            return native();
        };
        if hit {
            crate::diag::count("cell_translation_hits");
        }
        let (width, height, bits) = (c.w as usize, c.h as usize, c.bits);
        let words = || slice::from_raw_parts(bits as *const u16, width * height);
        let stamp = hd::texture_name(width, height, words());
        let mut label = canvas
            .labels
            .remove(&bits)
            .filter(|l| l.stamp == stamp)
            .unwrap_or_else(|| {
                let image = RgbaImage::from_fn(2 * width as u32, 2 * height as u32, |x, y| {
                    let p = words()[y as usize / 2 * width + x as usize / 2];
                    let [_, r, g, b] = hd::rgb555(p).to_be_bytes();
                    Rgba([r, g, b, label_alpha(p, c.key)])
                });
                Label {
                    stamp,
                    image,
                    line: None,
                }
            });
        let ok = native();
        if ok == 0 {
            return ok;
        }
        canvas.resources.remove(&bits);
        // AGS builds small tooltips one contiguous CP932 glyph at a time.
        let mut a = a;
        if !canvas.translations.is_empty() && small {
            let (mut span, mut source, base) = label
                .line
                .take()
                .filter(|(last, _, _)| last.r == a.l && last.t == a.t && last.b == a.b)
                .unwrap_or_else(|| (a, String::new(), label.image.clone()));
            span.r = a.r;
            source.push_str(&run);
            let translated = crate::glyph::active()
                .filter(|o| o.source == source)
                .and_then(|o| translate(&source, &canvas.translations, &o.key))
                .filter(|(_, hit)| *hit);
            crate::diag::text(
                "cell_line",
                span.l,
                span.t,
                span,
                &source,
                translated
                    .as_ref()
                    .map(|(l, _)| &l.plain)
                    .unwrap_or(&source),
            );
            if let Some((value, _)) = translated
                && let Some(full) = raster(span, span.l, span.t, font, &canvas.face, &value, rgb)
            {
                mask = full;
                a = span;
                label.image.clone_from(&base);
                crate::diag::count("cell_translation_hits");
            }
            label.line = Some((span, source, base));
        }
        label.stamp = hd::texture_name(width, height, words());

        let stride = 2 * (a.r - a.l) as usize;
        for (i, pixel) in mask.pixels().enumerate() {
            let [rr, gg, bb, alpha] = pixel.0;
            let color = u32::from_be_bytes([0, rr, gg, bb]);
            if alpha == 0 {
                continue;
            }
            let p = label.image.get_pixel_mut(
                2 * a.l as u32 + (i % stride) as u32,
                2 * a.t as u32 + (i / stride) as u32,
            );
            let [r, g, b, old] = p.0;
            let remain = u32::from(old) * (255 - u32::from(alpha)) / 255;
            let total = remain + u32::from(alpha);
            let [_, r, g, b] =
                mix(u32::from_be_bytes([0, r, g, b]), color, alpha.into(), total).to_be_bytes();
            *p = Rgba([r, g, b, total as u8]);
        }
        canvas.labels.insert(bits, label);
        ok
    }
}

use aoi_assets::context::{MULTILINE, Match, SequenceState, Table};
thread_local! {static SEQUENCE:std::cell::RefCell<SequenceState>=std::cell::RefCell::default();}
pub fn translations() -> Table {
    std::env::var_os("MODERN_AOI_TEXT_MAP")
        .and_then(|path| {
            std::fs::read_to_string(path)
                .map_err(|e| crate::trace(format_args!("text map: {e}")))
                .ok()
        })
        .map(|s| Table::parse(&s))
        .filter(|t| t.contextual)
        .unwrap_or_default()
}
fn translate(source: &str, map: &Table, key: &str) -> Option<(Line, bool)> {
    let Some(mut line) = Line::parse(source) else {
        SEQUENCE.with_borrow_mut(|s| s.interrupt(key));
        return None;
    };
    if key.is_empty() || !map.contextual {
        return Some((line, false));
    }
    line.context = key.to_owned();
    match SEQUENCE.with_borrow_mut(|state| state.lookup(map, key, source, &line.plain)) {
        Match::Hit(value, metric) => {
            let suppressed = metric == MULTILINE && value.is_empty();
            let Some(mut result) = line.localized(if suppressed { "\u{3000}" } else { value })
            else {
                SEQUENCE.with_borrow_mut(|s| s.interrupt(key));
                return None;
            };
            if metric == MULTILINE {
                crate::diag::count(if key == "ui" {
                    "translation_hit_ui"
                } else {
                    "translation_hit_context"
                });
                if suppressed {
                    crate::diag::count("translation_suppressed_lines");
                }
            }
            result.0.context = key.to_owned();
            crate::diag::count(metric);
            return Some(result);
        }
        Match::Stale => crate::diag::count("translation_stale_source"),
        Match::Ambiguous => crate::diag::count("context_ambiguous"),
        Match::Miss => {}
    }
    Some((line, false))
}

// Dragon's two-state menu buttons have text baked into the keyed artwork.
pub fn buttons(map: &Table, face: &[u16; 32]) -> std::collections::HashMap<String, Vec<u8>> {
    let Some(layout) = crate::input::layout() else {
        return Default::default();
    };
    layout
        .buttons
        .iter()
        .filter_map(|button| {
            let id = &button.filename;
            let key = &button.label;
            let Match::Hit(value, metric) = map.lookup("ui", key, key) else {
                return None;
            };
            crate::diag::count(metric);
            let line = Line::parse(value)?;
            let font = LOGFONTW {
                lfHeight: 24,
                lfWeight: 700,
                ..Default::default()
            };
            // The artwork only permits replacing the 114x31 interior. Center
            // measured coverage there without changing either button state.
            let image = raster(Rect::new(0, 0, 114, 31), 0, 0, font, face, &line, 0xffffff)?;
            let mut bounds = (228, 62, 0, 0);
            for (x, y, p) in image.enumerate_pixels() {
                if p.0[3] > 0 {
                    bounds = (
                        bounds.0.min(x),
                        bounds.1.min(y),
                        bounds.2.max(x + 1),
                        bounds.3.max(y + 1),
                    );
                }
            }
            let (l, t, r, b) = bounds;
            if r == 0 {
                return None;
            }
            let mut mask = vec![0; 340 * 90];
            let left = (340 - (r - l)) / 2;
            let top = (90 - (b - t)) / 2;
            for y in t..b {
                for x in l..r {
                    mask[((y - t + top) * 340 + x - l + left) as usize] =
                        image.get_pixel(x, y).0[3];
                }
            }
            Some((id.to_owned(), mask))
        })
        .collect()
}

// Only verified glyph-cache callers share the same cell-to-text layout.
pub unsafe fn capture_run(cell: usize) {
    unsafe {
        let line = *((cell + 0x2c) as *const *const i8);
        if line.is_null() {
            return;
        }
        let bytes = CStr::from_ptr(line).to_bytes();
        if bytes.is_empty() || bytes.len() > 2048 {
            return;
        }
        let (run, _, invalid) = SHIFT_JIS.decode(bytes);
        if invalid {
            return;
        }
        if let Ok(mut guard) = MAIN.try_lock()
            && let Some(canvas) = guard.as_mut()
        {
            let c = &*(cell as *const Cell);
            let rect = Rect::new(0, 0, c.w, c.h);
            let origin = crate::glyph::active();
            let key = origin.as_ref().map_or("", |o| o.key.as_str());
            if canvas.translations.contextual
                && let Some(o) = &origin
                && o.source != run
                && Line::parse(&run).is_none_or(|v| v.plain != o.source)
            {
                SEQUENCE.with_borrow_mut(|s| s.interrupt(key));
                crate::diag::count("translation_stale_source");
                crate::diag::contextual("glyph_run", 0, 0, rect, &run, &run, key);
                return;
            }
            let Some((line, hit)) = translate(&run, &canvas.translations, key) else {
                crate::diag::contextual("glyph_run", 0, 0, rect, &run, &run, key);
                crate::diag::count("unsupported_markup");
                return;
            };
            crate::diag::contextual("glyph_run", 0, 0, rect, &run, &line.plain, key);
            crate::diag::count(if hit {
                "translation_hits"
            } else {
                "translation_misses"
            });
            if c.h <= 96 && c.w <= 4096 {
                canvas.pending.insert(c.bits, line);
            }
        }
    }
}

pub fn run_label(
    c: &Cell,
    words: &[u16],
    stamp: &str,
    face: &[u16; 32],
    line: &Line,
) -> Option<Label> {
    if c.key != 0 || c.w > 4096 {
        return None;
    }
    let color = words
        .iter()
        .copied()
        .filter(|p| p & 0x7fff != 0)
        .max_by_key(|p| (p & 31) + ((p >> 5) & 31) + ((p >> 10) & 31))?;
    let font = LOGFONTW {
        lfHeight: c.h.min(28),
        lfWeight: 500,
        ..Default::default()
    };
    let image = raster(
        Rect::new(0, 0, c.w, c.h),
        0,
        0,
        font,
        face,
        line,
        hd::rgb555(color),
    )?;
    Some(Label {
        stamp: stamp.into(),
        image,
        line: None,
    })
}

// Only the opt-in probe DLL exposes this synthetic producer.
#[cfg(context_probe)]
#[unsafe(no_mangle)]
pub extern "C" fn context_fixture(dc: HDC, translated: bool) {
    let saved = {
        let mut guard = MAIN.lock().unwrap();
        let map = &mut guard.as_mut().unwrap().translations;
        let test = if translated {
            Table::parse(
                "context\tsource\ttarget\nfirst.box/first#0@2\tはい\t同意\nfirst.box/first#0@6\tはい\t接受\nsecond.box/second#0\tはい\t确认\nsecond.box/second#0@6\t旧\t错误\n",
            )
        } else {
            Table::default()
        };
        std::mem::replace(map, test)
    };
    for (i, origin) in crate::dragon::fixture().into_iter().enumerate() {
        let x = 32 + 144 * i as i32;
        let r = RECT {
            left: x,
            top: 105,
            right: x + 120,
            bottom: 133,
        };
        let bytes = SHIFT_JIS.encode("はい").0;
        unsafe {
            screen_text(
                dc,
                (x, 105),
                &r,
                Mode::Ext(ETO_CLIPPED, std::ptr::null()),
                &bytes,
                Some(origin),
                || {
                    ExtTextOutA(
                        dc,
                        x,
                        105,
                        ETO_CLIPPED,
                        &r,
                        bytes.as_ptr(),
                        bytes.len() as _,
                        std::ptr::null(),
                    )
                },
            );
        }
    }
    MAIN.lock().unwrap().as_mut().unwrap().translations = saved;
}

#[cfg(context_probe)]
#[unsafe(no_mangle)]
pub extern "C" fn glyph_fixture(cell: usize, old: bool, translated: bool, second: bool) {
    let origin = crate::glyph::fixture(old, second);
    let table = if translated {
        Table::parse(
            "context\tsource\ttarget\nnorth.box/hall.txt#0\tはい\t同意\nsouth.box/gate.txt#0\tはい\t确认\nnorth.box/hall.txt\tはい\t同意\nsouth.box/gate.txt\tはい\t确认\n",
        )
    } else {
        Table::default()
    };
    let saved = std::mem::replace(
        &mut MAIN.lock().unwrap().as_mut().unwrap().translations,
        table,
    );
    crate::glyph::sprite(Some(origin), 0, || {
        unsafe {
            capture_run(cell);
        }
        1
    });
    MAIN.lock().unwrap().as_mut().unwrap().translations = saved;
}

#[test]
fn consecutive_entry_lines_with_distinct_pool_indices() {
    let map = Table::parse("context\tsource\ttarget\nb/e\t前半\\n後半\t整句\nui\t戻る\t返回");
    for (ctx, source, want) in [
        ("b/e#1@2", "<s1>前半", "整句"),
        ("ui", "戻る", "返回"),
        ("b/e#2@4", "後半", "　"),
        ("b/e#2@4", "後半", "　"),
    ] {
        let (line, hit) = translate(source, &map, ctx).unwrap();
        assert!(hit);
        assert_eq!(line.plain, want);
    }
}
