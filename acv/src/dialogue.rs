//! Synchronous PgsvTd text calls own the glyph identity, never the D3D device.
use std::{cell::RefCell, collections::HashMap, sync::LazyLock};
use windows_sys::Win32::Graphics::Gdi::*;

#[derive(Clone, Copy)]
struct Span {
    ch: char,
    rect: [u32; 4],
    font: LOGFONTW,
    color: Option<Color>,
    observed: bool,
}
struct Run {
    body: Vec<char>,
    lines: Vec<Vec<char>>,
    pitch: Option<usize>,
    tag: String,
    piece: bool,
    dialogue: bool,
    inline_style: bool,
    pending: Option<Span>,
    current: Option<char>,
    last: Option<char>,
    cursor: usize,
    spans: Vec<Span>,
    invalid: bool,
    line: Option<(Vec<u8>, std::sync::Arc<Vec<u8>>)>,
    tile: Option<PieceTile>,
    widened: Vec<(char, char)>,
}
struct PieceTile {
    cell: [u32; 4],
    native: Vec<u8>,
    raster: Result<std::sync::Arc<Vec<u8>>, &'static str>,
}
thread_local! {
 static RUN:RefCell<Option<Run>>=const{RefCell::new(None)};
 static FONT:RefCell<Option<LOGFONTW>>=const{RefCell::new(None)};
 static TAG_FONTS:RefCell<HashMap<String,LOGFONTW>>=RefCell::new(HashMap::new());
 static PITCH_FONTS:RefCell<HashMap<usize,LOGFONTW>>=RefCell::new(HashMap::new());
 static CELL_FONTS:RefCell<HashMap<(usize,bool),LOGFONTW>>=RefCell::new(HashMap::new());
 static COLOR:std::cell::Cell<Option<(u32,u32)>>=const{std::cell::Cell::new(None)};
}
fn tag_pitch(tag: &str) -> Option<usize> {
    let bytes = tag.as_bytes();
    let i = bytes.iter().position(|&b| b == b'S')? + 1;
    let end = bytes[i..]
        .iter()
        .position(|b| !b.is_ascii_digit())
        .map_or(bytes.len(), |n| i + n);
    (end > i).then(|| tag[i..end].parse().ok()).flatten()
}
fn parse(s: &str, piece: bool) -> Option<Run> {
    static TAGS: LazyLock<Option<String>> =
        LazyLock::new(|| std::env::var("MODERN_AOI_DIALOGUE_TAGS").ok());
    let (tag, mut tail) = crate::text::split(s);
    if tag.is_empty() || tail.trim().is_empty() {
        return None;
    }
    let first = &tag[..tag.find(']')? + 1];
    let style = aoi_assets::dialogue_tag(first);
    if style.is_some()
        && TAGS
            .as_ref()
            .is_some_and(|allowed| !allowed.split(',').any(|t| t == first))
    {
        return None;
    }
    let mut body = Vec::new();
    let mut lines = vec![Vec::new()];
    let mut inline_style = false;
    while !tail.is_empty() {
        if let Some(rest) = crate::text::style(tail) {
            inline_style = true;
            tail = rest;
            continue;
        }
        let ch = tail.chars().next()?;
        if ch == '\r' {
            tail = &tail[1..];
            continue;
        }
        if ch == '|' || ch == '\n' {
            lines.push(Vec::new());
            tail = &tail[ch.len_utf8()..];
            continue;
        }
        if ch.is_control() {
            return None;
        }
        body.push(ch);
        lines.last_mut().unwrap().push(ch);
        tail = &tail[ch.len_utf8()..];
    }
    if lines.last().is_some_and(Vec::is_empty) {
        lines.pop();
    }
    Some(Run {
        body,
        lines,
        pitch: style.flatten().or_else(|| tag_pitch(first)),
        tag: tag.into(),
        piece,
        dialogue: style.is_some(),
        inline_style,
        pending: None,
        current: None,
        last: None,
        cursor: 0,
        spans: vec![],
        invalid: false,
        line: None,
        tile: None,
        widened: Vec::new(),
    })
}
pub fn scope<T>(enabled: bool, piece: bool, s: &str, call: impl FnOnce() -> T) -> T {
    let prev = RUN.replace(if enabled { parse(s, piece) } else { None });
    let result = call();
    RUN.replace(prev);
    result
}
pub fn detail(size: Option<(u32, u32)>, side: u32) -> String {
    RUN.with_borrow(|r| {
        let code = r
            .as_ref()
            .and_then(|v| v.last)
            .map(|c| format!("U+{:04X}\t{}", c as u32, c))
            .unwrap_or_else(|| "unknown\tunknown".into());
        let tag = r.as_ref().map_or("unknown", |r| r.tag.as_str());
        let (height, weight) =
            FONT.with_borrow(|f| f.as_ref().map_or((0, 0), |f| (f.lfHeight, f.lfWeight)));
        let (w, h) = size.unwrap_or_default();
        format!("{code}\ttag={tag}\tcell={w}x{h}\tpot={side}\theight={height}\tweight={weight}")
    })
}
pub fn piece_mode() -> bool {
    RUN.with_borrow(|r| r.as_ref().is_some_and(|run| run.piece))
}
pub fn piece_char() -> Option<char> {
    RUN.with_borrow_mut(|r| {
        let run = r.as_mut()?;
        if !run.piece || run.invalid {
            return None;
        }
        run.current = None;
        run.last.take()
    })
}
pub fn active() -> bool {
    RUN.with_borrow(Option::is_some)
}
pub fn color(dc: u32, rgb: u32) {
    COLOR.set(Some((dc, rgb)))
}
fn remember_font(lf: LOGFONTW) {
    FONT.replace(Some(lf));
    RUN.with_borrow(|run| {
        let Some(r) = run else { return };
        if r.inline_style {
            return;
        }
        TAG_FONTS.with_borrow_mut(|m| {
            m.insert(r.tag.clone(), lf);
        });
        if let Some(pitch) = r.pitch {
            PITCH_FONTS.with_borrow_mut(|m| {
                m.insert(pitch, lf);
            });
        }
    });
}
fn cached_font(r: &Run) -> Option<LOGFONTW> {
    TAG_FONTS
        .with_borrow(|m| m.get(&r.tag).copied())
        .or_else(|| {
            r.pitch
                .and_then(|p| PITCH_FONTS.with_borrow(|m| m.get(&p).copied()))
        })
        .or_else(|| r.spans.last().map(|s| s.font))
        .or_else(|| FONT.with_borrow(|f| *f))
}
fn normalize_logical(height: i32, cell_h: usize) -> Option<i32> {
    let mut logical = height.checked_abs()?;
    if logical > cell_h as i32 * 2 {
        logical /= 4;
    }
    (6..=128).contains(&logical).then_some(logical)
}
fn derived_logical(cell_h: usize, edged: bool) -> Option<i32> {
    let even = cell_h & !1;
    let logical = if edged { even.saturating_sub(4) } else { even } as i32;
    (6..=128).contains(&logical).then_some(logical)
}
fn resolve_font(span: Span, cell_h: usize, edged: bool) -> Result<(LOGFONTW, i32), &'static str> {
    if span.observed {
        let logical = normalize_logical(span.font.lfHeight, cell_h).ok_or("font_size")?;
        CELL_FONTS.with_borrow_mut(|m| {
            m.insert((cell_h, edged), span.font);
        });
        return Ok((span.font, logical));
    }
    if let Some(font) = CELL_FONTS.with_borrow(|m| m.get(&(cell_h, edged)).copied())
        && let Some(logical) = normalize_logical(font.lfHeight, cell_h)
    {
        return Ok((font, logical));
    }
    let derived = derived_logical(cell_h, edged);
    if let Some(logical) = normalize_logical(span.font.lfHeight, cell_h)
        && derived.is_none_or(|lo| (lo..=cell_h as i32).contains(&logical))
    {
        return Ok((span.font, logical));
    }
    let logical = derived.ok_or("font_size")?;
    Ok((span.font, logical))
}
pub fn font(handle: u32) {
    let mut lf = LOGFONTW::default();
    let n = size_of::<LOGFONTW>() as i32;
    if unsafe { GetObjectW(handle as _, n, (&mut lf as *mut LOGFONTW).cast()) } == n {
        remember_font(lf);
    }
}
// PgsvTd can widen glyphs during measurement. Keep the observed pairs
// local to this call, leaving the translated sentence untouched.
pub fn widened(code: u32, wide: u16) {
    RUN.with_borrow_mut(|run| {
        if let Some(r) = run
            && let (Some(raw), Some(glyph)) = (char::from_u32(code), char::from_u32(wide.into()))
            && !r.widened.contains(&(raw, glyph))
        {
            r.widened.push((raw, glyph));
        }
    });
}
impl Run {
    fn piece_index(&self, ch: char) -> Option<usize> {
        self.body[self.cursor..]
            .iter()
            .position(|&raw| raw == ch || self.widened.contains(&(raw, ch)))
    }
}
pub fn hint(code: u32) {
    RUN.with_borrow_mut(|r| {
        let Some(r) = r else { return };
        let Some(ch) = char::from_u32(code) else {
            return;
        };
        if r.piece && r.current.is_none() && r.piece_index(ch).is_some() {
            r.pending = r
                .spans
                .iter()
                .rev()
                .find(|s| s.ch == ch)
                .map(|&s| Span {
                    observed: false,
                    ..s
                })
                .or_else(|| {
                    cached_font(r).map(|font| Span {
                        ch,
                        rect: [0; 4],
                        font,
                        color: None,
                        observed: false,
                    })
                });
        }
    });
}
// Some builds use only the outline API for uncached pieces. Defer this
// observation until upload so a subsequent draw always takes precedence.
pub fn outline(code: u32, dc: u32) {
    let Some(font) = selected(dc) else { return };
    remember_font(font);
    RUN.with_borrow_mut(|run| {
        let Some(r) = run else { return };
        if r.current.is_none()
            && let Some(ch) = char::from_u32(code)
            && r.piece
        {
            r.pending = Some(Span {
                ch,
                rect: [0; 4],
                font,
                color: None,
                observed: true,
            });
        }
    });
}
pub fn upload() {
    if let Some(span) = RUN.with_borrow_mut(|r| r.as_mut()?.pending.take()) {
        record(span)
    }
}
fn selected(dc: u32) -> Option<LOGFONTW> {
    let mut lf = LOGFONTW::default();
    let n = size_of::<LOGFONTW>() as i32;
    unsafe {
        (GetObjectW(
            GetCurrentObject(dc as _, OBJ_FONT as u32),
            n,
            (&mut lf as *mut LOGFONTW).cast(),
        ) == n)
            .then_some(lf)
    }
}
pub fn draw(text: &str, dc: u32, rect: [u32; 4]) {
    let Some(font) = selected(dc) else {
        RUN.with_borrow_mut(|r| {
            if let Some(r) = r {
                r.invalid = true
            }
        });
        return;
    };
    remember_font(font);
    let rgb = unsafe { GetTextColor(dc as _) };
    let color = (COLOR.get() == Some((dc, rgb))).then_some([
        rgb as u8,
        (rgb >> 8) as u8,
        (rgb >> 16) as u8,
    ]);
    let mut x = rect[0];
    for ch in text.chars() {
        let mut units = [0; 2];
        let t = ch.encode_utf16(&mut units);
        let mut size = windows_sys::Win32::Foundation::SIZE::default();
        if unsafe { GetTextExtentPoint32W(dc as _, t.as_ptr(), t.len() as _, &mut size) } == 0
            || size.cx <= 0
        {
            return;
        }
        let right = x.saturating_add(size.cx as u32);
        record(Span {
            ch,
            font,
            color,
            rect: [x, rect[1], right, rect[3]],
            observed: true,
        });
        x = right;
    }
}
fn record(span: Span) {
    RUN.with_borrow_mut(|r| {
        let Some(r) = r else { return };
        r.pending = None;
        if r.piece && r.last.is_some() && r.current.is_some() {
            if r.last != Some(span.ch) {
                r.invalid = true;
                r.current = None;
                r.last = None;
            }
            return;
        }
        // Cached glyphs and indentation can produce no draw at all. Advance
        // only forward and label only the newly observed upload.
        if r.piece
            && let Some(skip) = r.piece_index(span.ch)
        {
            r.cursor += skip;
        } else if r.body.get(r.cursor) != Some(&span.ch) {
            r.invalid = !r.piece;
            r.last = None;
            r.current = None;
            return;
        }
        r.cursor += 1;
        r.last = Some(span.ch);
        r.current = r.last;
        r.spans.push(span);
    })
}
#[cfg(test)]
pub fn observe(code: u32, dc: u32) {
    if let Some(ch) = char::from_u32(code)
        && ch != '|'
    {
        let font = selected(dc)
            .or_else(|| FONT.with_borrow(|f| *f))
            .unwrap_or_default();
        FONT.replace(Some(font));
        record(Span {
            ch,
            font,
            color: Some([255, 203, 102]),
            rect: [0; 4],
            observed: true,
        });
    }
}
struct Glyph {
    w: usize,
    h: usize,
    mask: Vec<u8>,
}
fn glyph(
    code: u16,
    face: *const u16,
    height: i32,
    weight: i32,
    format: u32,
) -> Result<Glyph, &'static str> {
    unsafe {
        let dc = CreateCompatibleDC(std::ptr::null_mut());
        if dc.is_null() {
            return Err("create_dc");
        }
        let font = CreateFontW(
            height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET as _,
            0,
            0,
            ANTIALIASED_QUALITY as _,
            0,
            face,
        );
        let old = SelectObject(dc, font);
        let result = (|| {
            let mut index = 0;
            if font.is_null() || old.is_null() {
                return Err("select_font");
            }
            if GetGlyphIndicesW(dc, &code, 1, &mut index, GGI_MARK_NONEXISTING_GLYPHS) != 1
                || index == 0xffff
            {
                return Err("missing_glyph");
            }
            let mut m = MAT2::default();
            m.eM11.value = 1;
            m.eM22.value = 1;
            let mut g = GLYPHMETRICS::default();
            let n = GetGlyphOutlineW(dc, code.into(), format, &mut g, 0, std::ptr::null_mut(), &m);
            if !(1..=16384).contains(&n) {
                return Err("outline_size");
            }
            let mut bits = vec![0u8; n as usize];
            if GetGlyphOutlineW(
                dc,
                code.into(),
                format,
                &mut g,
                n,
                bits.as_mut_ptr().cast(),
                &m,
            ) != n
            {
                return Err("outline_read");
            }
            let (w, h) = (g.gmBlackBoxX as usize, g.gmBlackBoxY as usize);
            if !(1..=128).contains(&w)
                || !(1..=128).contains(&h)
                || w.next_multiple_of(4) * h != bits.len()
            {
                return Err("bitmap_layout");
            }
            let mask = bits
                .chunks(w.next_multiple_of(4))
                .flat_map(|row| row[..w].iter().copied())
                .collect();
            Ok(Glyph { w, h, mask })
        })();
        SelectObject(dc, old);
        DeleteObject(font);
        DeleteDC(dc);
        result
    }
}

type Color = [u8; 3];
struct Ink {
    fg: Color,
    edge: Color,
    cx: usize,
    cy: usize,
}
// The outside of an outlined cell is the edge. Pick the most saturated
// interior sample relative to that edge, independently for each slot.
fn ink(src: &[u8], w: usize, x: usize, width: usize, solid: Option<Color>) -> Option<Ink> {
    let (mut left, mut top, mut right, mut bottom) = (width, usize::MAX, 0, 0);
    let mut edge = None;
    let mut colors = Vec::new();
    for (y, row) in src.chunks_exact(w * 4).enumerate() {
        for (i, p) in row[x * 4..(x + width) * 4]
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
        {
            if p[3] < 32 {
                continue;
            }
            left = left.min(i);
            right = right.max(i);
            top = top.min(y);
            bottom = bottom.max(y);
            let color = [p[2], p[1], p[0]];
            edge.get_or_insert(color);
            if p[3] >= 224 {
                colors.push(color)
            }
        }
    }
    let edge = edge?;
    let fg = colors
        .into_iter()
        .max_by_key(|p| (0..3).map(|i| p[i].abs_diff(edge[i]) as u32).sum::<u32>())?;
    if (fg == edge && solid != Some(fg))
        || left == 0 && right + 1 == width && top == 0 && bottom + 1 == src.len() / (4 * w)
    {
        return None;
    }
    Some(Ink {
        fg,
        edge,
        cx: left + right + 1,
        cy: top + bottom + 1,
    })
}
// Compose coverage in premultiplied space, then return straight RGBA.
fn paint(dst: &mut [u8], stride: usize, x: usize, width: usize, g: &Glyph, ink: &Ink, hd: bool) {
    let h = dst.len() / 4 / stride;
    let pad = if hd { 3 } else { 1 };
    let ox = ink.cx.saturating_sub(g.w / 2).clamp(pad, width - g.w - pad);
    let oy = ink.cy.saturating_sub(g.h / 2).clamp(pad, h - g.h - pad);
    let mut outline = vec![0f32; width * h];
    let levels = if hd { 64. } else { 16. };
    for (i, &v) in g.mask.iter().enumerate().filter(|(_, v)| **v != 0) {
        let (a, b) = (ox + i % g.w, oy + i / g.w);
        for y in b - pad..=b + pad {
            for j in a - pad..=a + pad {
                let d = (a.abs_diff(j).pow(2) + b.abs_diff(y).pow(2)) as f32;
                let k = if hd {
                    (2.85 - d.sqrt()).clamp(0., 1.)
                } else {
                    1.
                };
                let p = &mut outline[y * width + j];
                *p = p.max(k * v as f32 / levels);
            }
        }
    }
    for (i, e) in outline.into_iter().enumerate() {
        if e == 0. {
            continue;
        }
        let (a, b) = (i % width, i / width);
        let f = if (ox..ox + g.w).contains(&a) && (oy..oy + g.h).contains(&b) {
            g.mask[(b - oy) * g.w + a - ox] as f32 / levels
        } else {
            0.
        };
        // Plain tooltip ink has no contrasting outline.
        let e = if ink.fg == ink.edge { 0. } else { e * (1. - f) };
        let alpha = f + e;
        if alpha == 0. {
            continue;
        }
        let p = &mut dst[(b * stride + x + a) * 4..][..4];
        for (j, v) in p[..3].iter_mut().enumerate() {
            *v = ((ink.fg[j] as f32 * f + ink.edge[j] as f32 * e) / alpha).round() as u8
        }
        p[3] = (alpha * 255.).round() as u8;
    }
}

fn pgsv_half(ch: char) -> bool {
    ch <= '\u{007f}' || ('\u{ff61}'..='\u{ff9f}').contains(&ch)
}

fn pgsv_grid(r: &Run, w: usize, h: usize) -> Option<Vec<(Span, [usize; 4])>> {
    let font = r.spans.last().map(|s| s.font).or_else(|| cached_font(r))?;
    let color = r.spans.iter().rev().find_map(|s| s.color).or_else(|| {
        COLOR
            .get()
            .map(|(_, rgb)| [rgb as u8, (rgb >> 8) as u8, (rgb >> 16) as u8])
    });
    let rows = r.lines.len();
    if rows == 0 {
        return None;
    }
    let max_units = r
        .lines
        .iter()
        .map(|line| {
            line.iter()
                .map(|&ch| if pgsv_half(ch) { 1usize } else { 2 })
                .sum::<usize>()
        })
        .max()
        .unwrap_or(0);
    if max_units == 0 {
        return None;
    }
    let mut logical = font.lfHeight.checked_abs()? as usize;
    let row_h = h / rows;
    if logical > row_h * 2 {
        logical /= 4;
    }
    let candidates = [r.pitch, Some(row_h), Some(logical)];
    let (fs, margin) = candidates.into_iter().flatten().find_map(|fs| {
        if !(6..=128).contains(&fs) || rows * fs > h {
            return None;
        }
        let rem = h - rows * fs;
        if !rem.is_multiple_of(2) {
            return None;
        }
        let margin = rem / 2;
        if margin > 8 {
            return None;
        }
        let expected_w = (max_units * fs) / 2 + 2 * margin;
        (w == expected_w || w == expected_w + 1 || w == expected_w.next_multiple_of(4))
            .then_some((fs, margin))
    })?;
    let mut out = Vec::with_capacity(r.body.len());
    for (row_idx, line) in r.lines.iter().enumerate() {
        let top = if row_idx == 0 {
            0
        } else {
            margin + row_idx * fs
        };
        let bottom = if row_idx + 1 == rows {
            h
        } else {
            margin + (row_idx + 1) * fs
        };
        let mut units = 0usize;
        for (col_idx, &ch) in line.iter().enumerate() {
            let u = if pgsv_half(ch) { 1 } else { 2 };
            let x = if col_idx == 0 {
                0
            } else {
                margin + (units * fs) / 2
            };
            units += u;
            let right = if col_idx + 1 == line.len() {
                (margin + (units * fs) / 2 + margin).min(w)
            } else {
                margin + (units * fs) / 2
            };
            let span = r
                .spans
                .iter()
                .find(|s| s.ch == ch)
                .copied()
                .unwrap_or(Span {
                    ch,
                    rect: [0; 4],
                    font,
                    color,
                    observed: false,
                });
            out.push((span, [x, top, right, bottom]));
        }
    }
    Some(out)
}

pub fn raster_cell(
    src: &[u8],
    cell: [u32; 4],
    rect: [u32; 4],
) -> Result<std::sync::Arc<Vec<u8>>, &'static str> {
    let [w, h, _, _] = cell;
    let [x, y, right, bottom] = rect;
    let piece = piece_mode();
    if piece && (x != 0 || y != 0) {
        return RUN.with_borrow(|r| {
            r.as_ref()
                .and_then(|r| r.tile.as_ref())
                .filter(|tile| tile.cell == cell && tile.native == src)
                .map_or(Err("missing_identity"), |tile| tile.raster.clone())
        });
    }
    if piece {
        RUN.with_borrow_mut(|r| r.as_mut().unwrap().tile = None);
        // The tooltip frame precedes the first glyph, after text measurement.
        if (w, h) == (4, 4)
            && src.len() == 64
            && src.as_chunks::<4>().0.iter().enumerate().all(|(i, p)| {
                if matches!(i, 5 | 6 | 9 | 10) {
                    p[3] == 0
                } else {
                    p[3] != 0 && p == &src[..4]
                }
            })
        {
            RUN.with_borrow_mut(|r| r.as_mut().unwrap().pending = None);
            return Err("decoration");
        }
    }
    upload();
    let result = raster(src, w as usize, h as usize);
    if piece && (right < w || bottom < h) && matches!(result, Ok(_) | Err("empty_piece")) {
        RUN.with_borrow_mut(|r| {
            r.as_mut().unwrap().tile = Some(PieceTile {
                cell,
                native: src.to_vec(),
                raster: result.clone(),
            })
        });
    }
    result
}

pub fn raster(src: &[u8], w: usize, h: usize) -> Result<std::sync::Arc<Vec<u8>>, &'static str> {
    RUN.with_borrow_mut(|run| {
        let r = run.as_mut().ok_or("outside_dialogue")?;
        if r.invalid {
            return Err("unmatched_layout");
        }
        if w == 0 || h == 0 || src.len() != w * h * 4 {
            return Err("cell_height");
        }
        // Indentation can upload a transparent cell before the first font observation.
        if r.piece
            && r.current.is_none_or(|ch| matches!(ch, ' ' | '　'))
            && src.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 0)
        {
            r.current = None;
            r.last = None;
            return Err("empty_piece");
        }
        let pitch = r.pitch.unwrap_or(h);
        let piece = r.piece
            || (r.body.len() > 1
                && w <= pitch + 2
                && r.spans.iter().all(|s| s.rect[0] == 0 && s.rect[1] == 0));
        if !piece && let Some((native, line)) = &r.line {
            return (native == src).then(|| line.clone()).ok_or("line_changed");
        }
        let placed: Vec<(Span, [usize; 4])> = if piece {
            let current = r.current.take().ok_or("missing_identity")?;
            let span = r
                .spans
                .last()
                .filter(|s| s.ch == current && r.last == Some(current))
                .ok_or("missing_identity")?;
            vec![(*span, [0, 0, w, h])]
        } else if r.spans.len() == r.body.len() {
            let fixed = h == pitch
                && w == pitch * r.spans.len()
                && r.spans
                    .iter()
                    .all(|s| s.ch as u32 >= 0x3000 && s.rect[0] == 0 && s.rect[1] == 0);
            let mut out = Vec::with_capacity(r.spans.len());
            let mut left = 0;
            let mut top = 0;
            let mut explicit_ok = true;
            for (i, &span) in r.spans.iter().enumerate() {
                let next = r.spans.get(i + 1);
                let (x, y, right, bottom) = if fixed {
                    (i * pitch, 0, (i + 1) * pitch, h)
                } else {
                    let [x, y, _, _] = span.rect.map(|v| v as usize);
                    let right = next
                        .filter(|n| n.rect[1] == span.rect[1])
                        .map_or(w, |n| n.rect[0] as usize);
                    let bottom = r.spans[i + 1..]
                        .iter()
                        .find(|n| n.rect[1] != span.rect[1])
                        .map_or(h, |n| n.rect[1] as usize);
                    (x, y, right, bottom)
                };
                if x != left
                    || y != top
                    || right > w
                    || bottom > h
                    || right <= x + 3
                    || bottom <= y + 3
                {
                    explicit_ok = false;
                    break;
                }
                left = if right == w { 0 } else { right };
                if right == w {
                    top = bottom
                }
                out.push((span, [x, y, right, bottom]));
            }
            if explicit_ok && left == 0 && top == h {
                out
            } else {
                pgsv_grid(r, w, h).ok_or("unmatched_layout")?
            }
        } else {
            pgsv_grid(r, w, h).ok_or("unmatched_layout")?
        };
        if placed.is_empty() {
            return Err("unmatched_layout");
        }
        let mut dst = vec![0; w * h * 16];
        for (span, [x, y, right, bottom]) in placed {
            if right > w || bottom > h || right <= x + 3 || bottom <= y + 3 {
                return Err("unmatched_layout");
            }
            let ch = span.ch;
            let width = right - x;
            let cell_h = bottom - y;
            let rows = &src[y * w * 4..bottom * w * 4];
            if ch.is_whitespace() {
                if rows.chunks_exact(w * 4).any(|row| {
                    row[x * 4..right * 4]
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .any(|p| p[3] > 0)
                }) {
                    return Err("unexpected_ink");
                }
                continue;
            }
            let c = u16::try_from(ch as u32).map_err(|_| "missing_glyph")?;
            let style = ink(rows, w, x, width, span.color).ok_or("ink_or_outline")?;
            let edged = style.fg != style.edge;
            let (font, logical) = resolve_font(span, cell_h, edged)?;
            let scale = if r.dialogue {
                crate::config::get().dialogue_scale
            } else {
                100
            };
            let mut em = (logical * 2 * scale + 50) / 100;
            let g = loop {
                let g = glyph(
                    c,
                    font.lfFaceName.as_ptr(),
                    -em,
                    font.lfWeight,
                    GGO_GRAY8_BITMAP,
                )
                .or_else(|e| {
                    if e == "missing_glyph" && ch == '♪' {
                        glyph(
                            c,
                            windows_sys::core::w!("Segoe UI Symbol"),
                            -em,
                            font.lfWeight,
                            GGO_GRAY8_BITMAP,
                        )
                    } else {
                        Err(e)
                    }
                })?;
                if g.w + 6 <= width * 2 && g.h + 6 <= cell_h * 2 {
                    break g;
                }
                em = (em * (width * 2 - 6) as i32 / g.w as i32)
                    .min(em * (cell_h * 2 - 6) as i32 / g.h as i32)
                    .min(em - 1);
                if em < 6 {
                    return Err("glyph_too_large");
                }
            };
            paint(
                &mut dst[y * w * 16..bottom * w * 16],
                w * 2,
                x * 2,
                width * 2,
                &g,
                &style,
                true,
            );
        }
        let dst = std::sync::Arc::new(dst);
        if !piece {
            r.line = Some((src.to_owned(), dst.clone()));
        }
        Ok(dst)
    })
}

#[cfg(test)]
pub fn sample(s: &str, pitch: usize, w: usize) -> Vec<u8> {
    let mut font = LOGFONTW {
        lfHeight: match pitch {
            20 => 18,
            28 => 104,
            _ => 26,
        },
        ..Default::default()
    };
    for (unit, c) in font
        .lfFaceName
        .iter_mut()
        .zip("Microsoft YaHei UI".encode_utf16())
    {
        *unit = c
    }
    FONT.replace(Some(font));
    let mut pixels = vec![0; pitch * w * 4];
    for (i, c) in s.encode_utf16().enumerate() {
        let g = glyph(
            c,
            font.lfFaceName.as_ptr(),
            if pitch == 20 { 18 } else { 26 },
            100,
            GGO_GRAY4_BITMAP,
        )
        .unwrap();
        let style = Ink {
            fg: if i < 2 { [255, 203, 102] } else { [255; 3] },
            edge: [8, 2, 12],
            cx: pitch / 2,
            cy: if c == 0x3002 { pitch - 6 } else { pitch / 2 },
        };
        paint(&mut pixels, w, i * pitch, pitch, &g, &style, false);
    }
    for p in pixels.as_chunks_mut::<4>().0 {
        p.swap(0, 2)
    }
    pixels
}
#[test]
fn dialogue_tags() {
    for (tag, pitch) in [
        ("[f9S30e0u]", Some(30)),
        ("[f9s6e0u]", Some(28)),
        ("[f9S28e0u]", Some(28)),
        ("[f8S32e0u]", Some(32)),
        ("[f8s4e2u]", None),
    ] {
        let r = parse(&format!("{tag}text"), true).unwrap();
        assert_eq!(r.pitch, pitch);
        assert_eq!(r.tag, tag);
    }
    for tag in [
        "[rs5c7e0]",
        "[s4e0]",
        "[K2S1]",
        "[f8S32e0]",
        "[f8S32e0u][s4]",
    ] {
        assert!(parse(&format!("{tag}text"), true).is_some())
    }
    assert!(parse("[f9Sxe0u]text", true).is_none());
}
#[test]
fn tooltip_cells_follow_native_line_breaks() {
    for tag in ["[s4r30]", "[s4r32]", "[s4c7e0r30]"] {
        let text = format!("{tag}技能|知识");
        scope(false, true, &text, || assert!(!active()));
        for piece in [true, false] {
            scope(true, piece, &text, || {
                assert!(active());
                sample("技", 20, 20);
                for c in "技能|知识".chars() {
                    observe(c as u32, 0);
                    if c == '|' {
                        assert!(raster(&[0; 1600], 20, 20).is_err());
                        continue;
                    }
                    let mut src = sample(&c.to_string(), 20, 20);
                    if tag == "[s4r30]" {
                        for p in src.as_chunks_mut::<4>().0 {
                            p[..3].copy_from_slice(&[102, 203, 255]);
                        }
                    }
                    let dst = raster(&src, 20, 20).unwrap();
                    assert_eq!(dst.len(), 40 * 40 * 4);
                    assert!(dst.as_chunks::<4>().0.contains(&[255, 203, 102, 255]));
                    assert_eq!(
                        dst.as_chunks::<4>().0.contains(&[8, 2, 12, 255]),
                        tag != "[s4r30]"
                    );
                }
            });
            assert!(!active());
        }
    }
    for tag in [
        "[s4r31]",
        "[s4c7e0]",
        "[s4c7e0r32]",
        "[s4r30][f9e0u]",
        "[s4r30][s4]",
        "[rs4r30]",
    ] {
        scope(true, true, &format!("{tag}技能|知识"), || {
            assert!(active())
        });
    }
    scope(true, true, "[rs5c7e0]确定选择\n继续吗？", || {
        assert!(active());
        RUN.with_borrow(|r| {
            let run = r.as_ref().unwrap();
            assert_eq!(run.lines.len(), 2);
            assert_eq!(run.body.iter().collect::<String>(), "确定选择继续吗？");
        });
    });
}
#[test]
fn scope_and_pieces() {
    for (tag, pitch, w) in [("[f9s6e0u]", 28, 28), ("[f9S30e0u]", 30, 32)] {
        let native = sample("黑", pitch, w);
        let s = format!("{tag}黑翁");
        scope(false, true, &s, || assert!(!active()));
        scope(true, true, &s, || {
            for ui in ["[K2S1]　", "提示", "[f9S30e0u]　"] {
                scope(true, true, ui, || assert!(!active()))
            }
            observe('外' as u32, 0);
            assert!(raster(&native, w, pitch).is_err());
            observe('黑' as u32, 0);
            let dst = raster(&native, w, pitch).unwrap();
            assert!(dst.as_chunks::<4>().0.contains(&[255, 203, 102, 255]));
            assert!(dst.as_chunks::<4>().0.contains(&[8, 2, 12, 255]));
            assert!(
                dst.as_chunks::<4>()
                    .0
                    .iter()
                    .any(|p| p[3] > 0 && p[3] < 255)
            );
            assert!(dst[..w * 8].iter().all(|&v| v == 0));
            assert!(raster(&native, w, pitch).is_err());
            observe('黑' as u32, 0);
            assert!(raster(&vec![0; native.len()], w, pitch).is_err());
        });
        assert!(!active());
    }
}
#[test]
fn selected_font_and_cached_piece() {
    let native = sample("黑", 30, 32);
    let mut lf = FONT.take().unwrap();
    lf.lfWeight = 100;
    unsafe {
        let dc = CreateCompatibleDC(std::ptr::null_mut());
        let font = CreateFontIndirectW(&lf);
        let old = SelectObject(dc, font);
        scope(true, true, "[f9S30e0u]黑黑", || {
            observe('黑' as u32, dc as u32);
            let first = raster(&native, 32, 30).unwrap();
            observe('黑' as u32, 0);
            assert_eq!(raster(&native, 32, 30).unwrap(), first);
            assert_eq!(GetCurrentObject(dc, OBJ_FONT as u32), font);
        });
        SelectObject(dc, old);
        DeleteObject(font);
        DeleteDC(dc);
    }
}
#[test]
fn skip_detail() {
    sample("黑", 30, 32);
    scope(true, true, "[f9S30e0u]黑", || {
        observe('黑' as u32, 0);
        let error = raster(&vec![0; 32 * 30 * 4], 32, 30).unwrap_err();
        let row = format!("text_skip\t{error}\t{}", detail(Some((32, 30)), 32));
        assert!(row.contains(
            "ink_or_outline\tU+9ED1\t黑\ttag=[f9S30e0u]\tcell=32x30\tpot=32\theight=26\tweight="
        ));
    });
}
#[test]
fn comparison() {
    let s = "师傅今天终于开张了。";
    let w = s.chars().count() * 30;
    let mut src = sample(s, 30, w);
    let dst = scope(true, false, &format!("[f9S30e0u]{s}"), || {
        for c in s.chars() {
            observe(c as u32, 0)
        }
        raster(&src, w, 30)
    })
    .unwrap();
    for p in src.as_chunks_mut::<4>().0 {
        p.swap(0, 2)
    }
    let before = image::RgbaImage::from_raw(w as _, 30, src).unwrap();
    let after = image::RgbaImage::from_raw((w * 2) as _, 60, (*dst).clone()).unwrap();
    let mut canvas =
        image::RgbaImage::from_pixel((w * 2 + 40) as _, 180, image::Rgba([40, 51, 69, 255]));
    use image::imageops::*;
    overlay(
        &mut canvas,
        &resize(&before, (w * 2) as _, 60, FilterType::Nearest),
        20,
        20,
    );
    overlay(&mut canvas, &after, 20, 100);
    if let Some(dir) = std::env::var_os("ACV_TEST_DIR") {
        canvas
            .save(std::path::PathBuf::from(dir).join("dialogue-compare.png"))
            .unwrap();
    }
}

#[test]
fn observed_width_conversion_is_scoped() {
    sample("中", 30, 32);
    for converted in [true, false] {
        scope(true, true, "[f9S30e0u]A中", || {
            if converted {
                widened('A' as u32, 'Ａ' as u16);
            }
            hint('Ａ' as u32);
            upload();
            assert_eq!(piece_char(), converted.then_some('Ａ'));
            observe('中' as u32, 0);
            assert_eq!(piece_char(), Some('中'));
        });
    }
}
#[test]
fn tiled_piece_and_tooltip_border() {
    let native = sample("A", 30, 16);
    let cell = [16, 30, 0, 1];
    scope(true, true, "[rs3l5L2c7e0]AB", || {
        hint('B' as u32);
        let mut border = [255; 64];
        for i in [5, 6, 9, 10] {
            border[i * 4 + 3] = 0;
        }
        assert_eq!(
            raster_cell(&border, [4, 4, 0, 2], [0, 0, 4, 4]).unwrap_err(),
            "decoration"
        );
        assert_eq!(piece_char(), None);
        hint('A' as u32);
        let top = raster_cell(&native, cell, [0, 0, 16, 16]).unwrap();
        assert_eq!(piece_char(), Some('A'));
        let bottom = raster_cell(&native, cell, [0, 16, 16, 30]).unwrap();
        assert!(std::sync::Arc::ptr_eq(&top, &bottom));
        assert_eq!(piece_char(), None);
        assert!(raster_cell(&native, [16, 30, 0, 3], [0, 16, 16, 30]).is_err());
        let mut changed = native.clone();
        changed[0] ^= 1;
        assert!(raster_cell(&changed, cell, [0, 16, 16, 30]).is_err());
        let blank = [0; 12 * 20 * 4];
        for rect in [[0, 0, 10, 16], [0, 16, 10, 20]] {
            assert_eq!(
                raster_cell(&blank, [12, 20, 0, 4], rect).unwrap_err(),
                "empty_piece"
            );
            assert_eq!(piece_char(), None);
        }
    });
}
#[test]
fn padded_grid_and_terminal_break() {
    sample("中", 30, 32);
    scope(true, false, "[S22c7e0]甲乙丙|", || {
        RUN.with_borrow(|run| {
            let r = run.as_ref().unwrap();
            let grid = pgsv_grid(r, 68, 22).unwrap();
            assert_eq!(grid[2].1, [44, 0, 66, 22]);
            assert!(pgsv_grid(r, 69, 22).is_none());
        })
    });
    let native = sample("中", 30, 32);
    scope(true, true, "[f9S30e0u]♪", || {
        observe('♪' as u32, 0);
        assert!(raster(&native, 32, 30).is_ok());
    });
}
#[test]
fn transparent_piece_does_not_consume_next_glyph() {
    let native = sample("中", 30, 32);
    for space in [' ', '　'] {
        scope(true, true, &format!("[f9S30e0u]{space}中"), || {
            assert!(piece_mode());
            assert_eq!(
                raster(&[0; 32 * 30 * 4], 32, 30).unwrap_err(),
                "empty_piece"
            );
            assert_eq!(piece_char(), None);
            assert_eq!(raster(&native, 32, 30).unwrap_err(), "missing_identity");
            hint('中' as u32);
            upload();
            assert!(raster(&native, 32, 30).is_ok());
            assert_eq!(piece_char(), Some('中'));
        });
    }
}
#[test]
fn ordered_draw_only_and_confirmed_pieces() {
    unsafe {
        let dc = CreateCompatibleDC(std::ptr::null_mut());
        for aux in [false, true] {
            scope(true, true, "[rs5c7e0]AA[S22c7e0]中[abc]😀", || {
                for c in "AA中[abc]😀".chars() {
                    if aux {
                        outline(c as u32, dc as u32)
                    }
                    draw(&c.to_string(), dc as u32, [0, 0, 32, 32]);
                    upload();
                    assert_eq!(piece_char(), Some(c));
                    assert_eq!(piece_char(), None)
                }
            });
        }
        DeleteDC(dc);
    }
}
#[test]
fn mixed_spans_and_atomic_retention() {
    for (tag, text, solid) in [("[s2c7]", "Ver1.02", true), ("[S22c7e0]", "第3日", false)] {
        let n = text.chars().count();
        let mut pixels = sample(text, 30, 30 * n);
        if solid {
            for p in pixels.as_chunks_mut::<4>().0 {
                p[..3].copy_from_slice(&[102, 203, 255]);
            }
        }
        let font = FONT.with_borrow(|f| f.unwrap());
        scope(true, false, &format!("{tag}{text}"), || {
            for (i, ch) in text.chars().enumerate() {
                assert!(raster(&pixels, n * 30, 30).is_err());
                record(Span {
                    ch,
                    font,
                    color: solid.then_some([255, 203, 102]),
                    rect: [i as u32 * 30, 0, (i as u32 + 1) * 30, 30],
                    observed: true,
                });
            }
            assert!(raster(&pixels, n * 30, 30).is_ok())
        });
        scope(true, false, "[s2c7]A\u{ffff}", || {
            for (i, ch) in ['A', '\u{ffff}'].into_iter().enumerate() {
                record(Span {
                    ch,
                    font,
                    color: solid.then_some([255, 203, 102]),
                    rect: [i as u32 * 30, 0, 60, 30],
                    observed: true,
                });
            }
            assert_eq!(raster(&pixels, n * 30, 30).unwrap_err(), "missing_glyph");
        });
    }
}
#[test]
fn cross_sentence_glyph_cache_and_native_grid() {
    let native = sample("黑", 30, 32);
    // Cross-sentence glyph cache hit: FONT was populated by a previous sentence,
    // an earlier char hits the texture cell cache (no upload), and the next char
    // hits PgsvTd's glyph cache (hint only, no DrawTextExW/GetGlyphOutlineW).
    scope(true, true, "[f9S30e0u]翁黑", || {
        hint('翁' as u32); // cell-cache hit: no upload follows
        hint('黑' as u32); // glyph-cache hit: upload follows without GDI
        upload();
        assert!(raster(&native, 32, 30).is_ok());
        assert_eq!(piece_char(), Some('黑'));
    });
    // Native PgsvTd half-width/full-width grid in CreateTextFull with glyph cache hits.
    let mut cell = vec![0u8; 45 * 30 * 4];
    let left = sample("第", 30, 30);
    let mid = sample("3", 30, 15);
    for y in 0..30 {
        cell[y * 45 * 4..(y * 45 + 30) * 4].copy_from_slice(&left[y * 30 * 4..(y + 1) * 30 * 4]);
        cell[(y * 45 + 30) * 4..(y * 45 + 45) * 4]
            .copy_from_slice(&mid[y * 15 * 4..(y + 1) * 15 * 4]);
    }
    scope(true, false, "[S30c7e0]第3", || {
        assert!(raster(&cell, 45, 30).is_ok());
    });
    // 4x supersampled AA font height (e.g. 36px font -> lfHeight = 144) scales cleanly.
    let mut lf = FONT.with_borrow(|f| f.unwrap());
    lf.lfHeight = 144;
    FONT.replace(Some(lf));
    let big = sample("黑", 36, 36);
    FONT.replace(Some(lf));
    scope(true, true, "[f9S36e0u]黑", || {
        hint('黑' as u32);
        upload();
        assert!(raster(&big, 36, 36).is_ok());
    });
}
#[test]
fn cached_glyph_preserves_tag_font_across_intervening_sizes() {
    let big = sample("在", 30, 32);
    let mut big_lf = FONT.with_borrow(|f| f.unwrap());
    big_lf.lfHeight = 26;
    let mut small_lf = big_lf;
    small_lf.lfHeight = 16;
    // Dialogue tag records its 26px native font.
    scope(true, true, "[f9S30e0u]在", || {
        remember_font(big_lf);
    });
    // Intervening speaker/tooltip tag overwrites global FONT with 16px.
    scope(true, true, "[rs3l5L2c7e0]说明", || {
        remember_font(small_lf);
    });
    assert_eq!(FONT.with_borrow(|f| f.unwrap().lfHeight), 16);
    // Next dialogue sentence starts with a cached glyph (hint only, no CreateFontW):
    // must use [f9S30e0u]'s 26px font instead of the stale 16px global FONT.
    scope(true, true, "[f9S30e0u]在进行", || {
        hint('在' as u32);
        upload();
        let h = RUN.with_borrow(|r| r.as_ref().unwrap().spans[0].font.lfHeight);
        assert_eq!(h, 26);
        assert!(raster(&big, 32, 30).is_ok());
    });
    // Color-variant tag with same S30 pitch also resolves the 26px pitch font.
    scope(true, true, "[f9S30c1e0u]在", || {
        hint('在' as u32);
        upload();
        let h = RUN.with_borrow(|r| r.as_ref().unwrap().spans[0].font.lfHeight);
        assert_eq!(h, 26);
    });
    // Cross-tag s-slot and cold cache hits must match the native cell height
    // rather than inheriting a mismatched global FONT.
    TAG_FONTS.with_borrow_mut(HashMap::clear);
    PITCH_FONTS.with_borrow_mut(HashMap::clear);
    CELL_FONTS.with_borrow_mut(HashMap::clear);
    FONT.replace(Some(small_lf));
    let mut observed_lf = big_lf;
    observed_lf.lfHeight = 26;
    let miss_raster = scope(true, true, "[f9S30e0u]在", || {
        record(Span {
            ch: '在',
            rect: [0; 4],
            font: observed_lf,
            color: None,
            observed: true,
        });
        raster(&big, 32, 30).unwrap()
    });
    TAG_FONTS.with_borrow_mut(HashMap::clear);
    PITCH_FONTS.with_borrow_mut(HashMap::clear);
    CELL_FONTS.with_borrow_mut(HashMap::clear);
    FONT.replace(Some(small_lf));
    let cold_hit_raster = scope(true, true, "[f9S30e0u]在", || {
        hint('在' as u32);
        upload();
        raster(&big, 32, 30).unwrap()
    });
    assert_eq!(cold_hit_raster, miss_raster);
    assert_eq!(derived_logical(30, true), Some(26));
    assert_eq!(derived_logical(24, true), Some(20));
    assert_eq!(derived_logical(22, true), Some(18));
    assert_eq!(derived_logical(20, true), Some(16));
    assert_eq!(derived_logical(14, false), Some(14));
}
