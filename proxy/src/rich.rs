//! AGS glyph runs and translated screen/Cell lines share the same 2x layout.
use crate::{
    canvas::{Rect, mix},
    diag,
};
use aoi_assets::hd::{Rgba, RgbaImage, rgb555};
use std::{collections::HashMap, ptr::null_mut};
use windows_sys::Win32::{Foundation::SIZE, Graphics::Gdi::*};

// Green and Sounan share a palette for inline color tags.
const PALETTE: [u16; 10] = [
    0x421, 0x7c00, 0x3e0, 31, 0x7fe0, 0x3ff, 0x7c1f, 0x7fff, 0x3def, 0,
];
const HEIGHT: [i32; 10] = [10, 12, 14, 16, 20, 24, 28, 32, 40, 48];

#[derive(Default, Clone, Copy, Debug, PartialEq)]
struct Style {
    size: Option<i32>,
    color: Option<u32>,
    edge: Option<u32>,
}
#[derive(Clone, Copy)]
struct Glyph {
    ch: char,
    style: Style,
}
pub struct Line {
    glyphs: Vec<Glyph>,
    pub plain: String,
    pub context: String,
}

impl Line {
    pub fn parse(text: &str) -> Option<Self> {
        let mut chars = text.chars();
        let mut style = Style::default();
        let mut glyphs = Vec::new();
        let mut plain = String::new();
        while let Some(ch) = chars.next() {
            if ch == '<' {
                let mut seen = false;
                loop {
                    match chars.next()? {
                        '>' if seen => break,
                        // AGS width conversion marker, never a font decoration.
                        'u' => {}
                        op @ ('s' | 'c' | 'e') => {
                            let idx = chars.next()?.to_digit(10)? as usize;
                            match op {
                                's' => style.size = Some(HEIGHT[idx]),
                                'c' => style.color = Some(rgb555(PALETTE[idx])),
                                _ => style.edge = Some(rgb555(PALETTE[idx])),
                            }
                        }
                        _ => return None,
                    }
                    seen = true;
                }
            } else {
                if ch.is_control() || ch == '|' {
                    return None;
                }
                glyphs.push(Glyph { ch, style });
                plain.push(ch);
            }
        }
        (!glyphs.is_empty()).then_some(Self {
            glyphs,
            plain,
            context: String::new(),
        })
    }

    #[cfg(test)]
    pub fn translate(source: &str, map: &HashMap<String, String>) -> Option<(Self, bool)> {
        let original = Self::parse(source)?;
        let Some(value) = map.get(source).or_else(|| map.get(&original.plain)) else {
            return Some((original, false));
        };
        original.localized(value)
    }
    pub fn localized(self, value: &str) -> Option<(Self, bool)> {
        let original = self;
        let mut line = Self::parse(value)?;
        // Explicit target markup overrides the source. Redistribute unmarked
        // translations by character position, never by UTF-8 or CP932 byte count.
        if !value.contains('<') {
            let n = line.glyphs.len();
            for (i, g) in line.glyphs.iter_mut().enumerate() {
                g.style = original.glyphs
                    [(i as u64 * original.glyphs.len() as u64 / n as u64) as usize]
                    .style;
            }
        }
        Some((line, true))
    }
}

struct Fonts {
    dc: HDC,
    base: LOGFONTW,
    fonts: HashMap<i32, HFONT>,
}
impl Drop for Fonts {
    fn drop(&mut self) {
        unsafe {
            DeleteDC(self.dc);
            for f in self.fonts.values() {
                DeleteObject(*f);
            }
        }
    }
}
impl Fonts {
    fn select(&mut self, height: i32) -> Option<()> {
        unsafe {
            let font = self.fonts.entry(height).or_insert_with(|| {
                let desc = LOGFONTW {
                    lfHeight: height,
                    ..self.base
                };
                CreateFontIndirectW(&desc)
            });
            if font.is_null() || SelectObject(self.dc, *font).is_null() {
                return None;
            }
            Some(())
        }
    }
}

#[derive(Clone, Copy)]
struct Metric {
    ch: char,
    w: i32,
    h: i32,
    font: i32,
}
struct Row {
    start: usize,
    end: usize,
    height: i32,
}
fn wrap(metrics: &[Metric], width: i32, height: i32) -> Option<Vec<Row>> {
    let mut rows = Vec::new();
    let mut start = 0;
    let mut y = 0;
    while start < metrics.len() {
        let mut end = start;
        let mut advance = 0;
        let mut boundary = start;
        while end < metrics.len() {
            let m = metrics[end];
            if advance + m.w > width {
                break;
            }
            advance += m.w;
            end += 1;
            if end == metrics.len()
                || m.ch.is_whitespace()
                || ((!m.ch.is_ascii() || !metrics[end].ch.is_ascii())
                    && !"，。、！？：；」』）".contains(metrics[end].ch)
                    && !"「『（".contains(m.ch))
            {
                boundary = end
            }
        }
        if end == start {
            return None;
        }
        if boundary > start {
            end = boundary
        }
        let h = metrics[start..end].iter().map(|m| m.h).max()?;
        y += h;
        if y > height {
            return None;
        }
        rows.push(Row {
            start,
            end,
            height: h,
        });
        start = end;
    }
    Some(rows)
}
fn scaled(height: i32, percent: i32) -> i32 {
    let size = i64::from(height).abs();
    height.signum() * ((size * i64::from(percent) / 100).max(18.min(size)) as i32)
}

#[derive(Default)]
pub struct Layout<'a> {
    pub flags: Option<u32>,
    pub advances: Option<&'a [i32]>,
    pub bounds: Option<Rect>,
}
pub fn raster(
    rect: Rect,
    x: i32,
    y: i32,
    font: LOGFONTW,
    face: &[u16; 32],
    line: &Line,
    color: u32,
) -> Option<RgbaImage> {
    raster_layout(rect, (x, y), font, face, line, color, Layout::default())
}
pub fn raster_layout(
    rect: Rect,
    (x, y): (i32, i32),
    mut font: LOGFONTW,
    face: &[u16; 32],
    line: &Line,
    color: u32,
    mode: Layout<'_>,
) -> Option<RgbaImage> {
    let flags = mode.flags.unwrap_or_default();
    let bounds = mode.bounds.unwrap_or(rect);
    if mode.advances.is_some_and(|a| a.len() != line.glyphs.len()) {
        return None;
    }
    let (w, h) = ((rect.r - rect.l) * 2, (rect.b - rect.t) * 2);
    if !(1..=8192).contains(&w) || !(1..=8192).contains(&h) {
        return None;
    }
    let edge = i32::from(line.glyphs.iter().any(|g| g.style.edge.is_some())) * 2;
    let (left, top) = (2 * (x - rect.l) + edge, 2 * (y - rect.t) + edge);
    let height = font.lfHeight.checked_mul(2)?;
    font.lfWidth = 0;
    font.lfCharSet = DEFAULT_CHARSET;
    font.lfQuality = ANTIALIASED_QUALITY;
    font.lfFaceName = *face;
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        if dc.is_null() {
            return None;
        }
        let mut fonts = Fonts {
            dc,
            base: font,
            fonts: HashMap::new(),
        };
        let mut metrics = Vec::new();
        let mut layout = None;
        for pct in [100, 95, 90, 85, 80, 75, 70, 65, 60, 55, 50, 45, 40] {
            metrics.clear();
            for g in &line.glyphs {
                let f = scaled(g.style.size.map_or(height, |v| v * 2), pct);
                fonts.select(f)?;
                let mut size = SIZE::default();
                let mut buf = [0; 2];
                let text = g.ch.encode_utf16(&mut buf);
                if GetTextExtentPoint32W(dc, text.as_ptr(), text.len() as _, &mut size) == 0 {
                    return None;
                }
                metrics.push(Metric {
                    ch: g.ch,
                    w: size.cx,
                    h: size.cy,
                    font: f,
                });
            }
            let width = 2 * (bounds.r - x) - 2 * edge;
            let height = 2 * (bounds.b - y) - 2 * edge;
            let single =
                mode.flags.is_some() && (flags & DT_SINGLELINE != 0 || flags & DT_WORDBREAK == 0);
            let rows = if mode.advances.is_some() || single && flags & DT_NOCLIP != 0 {
                Some(vec![Row {
                    start: 0,
                    end: metrics.len(),
                    height: metrics.iter().map(|m| m.h).max()?,
                }])
            } else {
                wrap(&metrics, width, height).filter(|rows| !single || rows.len() == 1)
            };
            if let Some(rows) = rows {
                if rows.len() > 1 {
                    diag::count("wrapped_lines");
                }
                if pct < 100 {
                    diag::count("fitted_lines");
                }
                layout = Some(rows);
                break;
            }
        }
        diag::extent(x, y, rect, &line.plain, &line.context, layout.is_none());
        let rows = layout?;
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as _,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = null_mut();
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if bitmap.is_null() {
            return None;
        }
        let old = SelectObject(dc, bitmap);
        let result = (|| {
            if old.is_null() {
                return None;
            }
            PatBlt(dc, 0, 0, w, h, BLACKNESS);
            SetTextColor(dc, 0xffffff);
            SetBkMode(dc, TRANSPARENT as _);
            let mut pen_y = top;
            if flags & DT_VCENTER != 0 && flags & DT_SINGLELINE != 0 {
                pen_y += (bounds.b - y) - rows.first()?.height / 2;
            }
            let mut positions = Vec::new();
            for row in rows {
                let mut pen_x = left;
                let space = 2 * (bounds.r - x)
                    - 2 * edge
                    - metrics[row.start..row.end].iter().map(|m| m.w).sum::<i32>();
                if flags & DT_CENTER != 0 {
                    pen_x += space / 2
                } else if flags & DT_RIGHT != 0 {
                    pen_x += space
                }
                for (g, m) in line.glyphs[row.start..row.end]
                    .iter()
                    .zip(&metrics[row.start..row.end])
                {
                    fonts.select(m.font)?;
                    let mut buf = [0; 2];
                    let text = g.ch.encode_utf16(&mut buf);
                    let py = pen_y + row.height - m.h;
                    if TextOutW(dc, pen_x, py, text.as_ptr(), text.len() as _) == 0 {
                        return None;
                    }
                    positions.push((pen_x, py));
                    pen_x += mode.advances.map_or(m.w, |a| a[positions.len() - 1] * 2);
                }
                pen_y += row.height;
            }
            GdiFlush();
            let mask = std::slice::from_raw_parts(bits.cast::<u32>(), (w * h) as usize);
            Some(colorize(
                (w, h),
                mask,
                line,
                &metrics,
                &positions,
                edge,
                color,
            ))
        })();
        SelectObject(dc, old);
        DeleteObject(bitmap);
        result
    }
}

// Paint all outlines first so neighboring glyphs cannot cover foreground ink.
fn colorize(
    (w, h): (i32, i32),
    mask: &[u32],
    line: &Line,
    metrics: &[Metric],
    positions: &[(i32, i32)],
    edge: i32,
    color: u32,
) -> RgbaImage {
    let mut image = RgbaImage::new(w as _, h as _);
    for outline in [true, false] {
        for ((g, m), &(px, py)) in line.glyphs.iter().zip(metrics).zip(positions) {
            let ink = if outline {
                let Some(c) = g.style.edge else { continue };
                c
            } else {
                g.style.color.unwrap_or(color)
            };
            for v in py.max(0)..(py + m.h).min(h) {
                for u in px.max(0)..(px + m.w).min(w) {
                    let alpha = mask[(v * w + u) as usize] as u8;
                    if alpha == 0 {
                        continue;
                    }
                    if outline {
                        stroke(&mut image, (u, v), edge, ink, alpha);
                    } else {
                        let p = image.get_pixel_mut(u as _, v as _);
                        let [r, g, b, a] = p.0;
                        let total = alpha as u32 + a as u32 * (255 - alpha as u32) / 255;
                        let [_, r, g, b] =
                            mix(u32::from_be_bytes([0, r, g, b]), ink, alpha.into(), total)
                                .to_be_bytes();
                        *p = Rgba([r, g, b, total as _]);
                    }
                }
            }
        }
    }
    image
}
fn stroke(image: &mut RgbaImage, (u, v): (i32, i32), radius: i32, ink: u32, alpha: u8) {
    let [_, r, g, b] = ink.to_be_bytes();
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            if dx * dx + dy * dy <= radius * radius
                && let Some(p) = image.get_pixel_mut_checked((u + dx) as _, (v + dy) as _)
                && p.0[3] < alpha
            {
                *p = Rgba([r, g, b, alpha]);
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dialogue_width_marker_preserves_ink() {
        let font = LOGFONTW {
            lfHeight: 24,
            ..Default::default()
        };
        let map = HashMap::from([("試験".into(), "测试".into())]);
        for (tag, reference) in [("<s6><u>", "<s6>"), ("<s6e0u>", "<s6e0>")] {
            for translations in [&HashMap::new(), &map] {
                let render = |prefix: &str| {
                    let (line, _) =
                        Line::translate(&format!("{prefix}試験"), translations).unwrap();
                    raster(
                        Rect::new(0, 0, 128, 48),
                        0,
                        0,
                        font,
                        &[0; 32],
                        &line,
                        0xffffff,
                    )
                    .unwrap()
                };
                assert_eq!(render(tag), render(reference));
            }
        }
    }
    #[test]
    fn style_and_inheritance() {
        let s = "<s6e0u>甲<s4c0>乙";
        let line = Line::parse(s).unwrap();
        assert_eq!(line.plain, "甲乙");
        assert_eq!(
            line.glyphs[0].style,
            Style {
                size: Some(28),
                edge: Some(0x080808),
                color: None
            }
        );
        assert_eq!(line.glyphs[1].style.size, Some(20));
        assert_eq!(line.glyphs[1].style.color, Some(0x080808));
        let mut map = HashMap::from([("甲乙".into(), "一二三四".into())]);
        let (t, hit) = Line::translate(s, &map).unwrap();
        assert!(hit);
        assert_eq!(t.glyphs[2].style, line.glyphs[1].style);
        map.insert(s.into(), "<s6><c7>文字<c1>色".into());
        let (t, _) = Line::translate(s, &map).unwrap();
        assert_eq!(t.plain, "文字色");
        assert_eq!(t.glyphs[0].style.color, Some(0xffffff));
        assert_eq!(t.glyphs[2].style.color, Some(0xff0000));
        for invalid in [
            "甲<r>乙",
            "<s6q>甲",
            "<s10>甲",
            "<c>甲",
            "甲<>",
            "<s1",
            "<e->甲",
        ] {
            assert!(Line::parse(invalid).is_none())
        }
    }
    #[test]
    fn cjk_and_spaces() {
        let metrics = |s: &str| {
            s.chars()
                .map(|ch| Metric {
                    ch,
                    w: 10,
                    h: 16,
                    font: 16,
                })
                .collect::<Vec<_>>()
        };
        let m = metrics("蓝天白云，山川河流");
        assert_eq!(wrap(&m, 40, 48).unwrap()[0].end, 3);
        assert!(wrap(&m, 40, 16).is_none());
        assert_eq!(wrap(&metrics("aa bbbb"), 40, 32).unwrap()[0].end, 3);
        assert_eq!(scaled(-24, 60), -18);
    }
    #[test]
    fn dragon_long_rich_run() {
        let line = Line::parse("<s6><c3>在小王国的北方，<c7><s4>沿着山路向前走，穿过树林之后还能看到远处的河流和山谷。经过石桥后，向左转就能看见村口的小路。沿着小路再走一段，背后是高高的山坡，千万记得在天黑之前<c1>回来。").unwrap();
        let mut face = [0; 32];
        for (dst, unit) in face.iter_mut().zip("Source Han Sans SC".encode_utf16()) {
            *dst = unit;
        }
        let image = raster(
            Rect::new(0, 0, 480, 24),
            0,
            0,
            LOGFONTW::default(),
            &face,
            &line,
            0xffffff,
        )
        .unwrap();
        // A tall single line can cross the midpoint. Check that the final
        // red phrase starts on a new row below the initial blue phrase.
        let ink = |rgb: [u8; 3]| {
            image
                .enumerate_pixels()
                .filter_map(move |(_, y, p)| (p[3] > 0 && p.0[..3] == rgb).then_some(y))
        };
        let first_bottom = ink([0, 0, 255]).max().unwrap();
        let last_top = ink([255, 0, 0]).min().unwrap();
        assert!(first_bottom < last_top);
        assert!(ink([255, 0, 0]).any(|y| y >= 24));
    }
    #[test]
    fn fitted_single_row() {
        let f = LOGFONTW {
            lfHeight: 30,
            ..Default::default()
        };
        let line = Line::parse("自动适应宽度").unwrap();
        let image = raster(Rect::new(0, 0, 110, 30), 0, 0, f, &[0; 32], &line, 0xffffff).unwrap();
        assert!(image.pixels().any(|p| p.0[3] > 128));
        assert!(raster(Rect::new(0, 0, 8, 10), 0, 0, f, &[0; 32], &line, 0xffffff).is_none());
    }
}
