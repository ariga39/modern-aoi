//! Dragon x86 layout. All fields are 32-bit, including the addresses.
use aoi_assets::hd;
use std::{collections::HashMap, path::PathBuf, slice};
use windows_sys::Win32::Graphics::Gdi::*;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Screen {
    pub children: [usize; 20],
    pub hwnd: usize,
    pub w: i32,
    pub h: i32,
    pub sx: i32,
    pub sy: i32,
    pub vw: i32,
    pub vh: i32,
    pub dx: i32,
    pub dy: i32,
    pub dc: usize,
    pub bitmap: usize,
    pub old: usize,
    pub bits: usize,
    pub immediate: i32,
    pub dirty: i32,
    pub damage: Rect,
    pub clip: Rect,
    pub reserved: [i32; 3],
    pub zx: i32,
    pub zy: i32,
}
#[repr(C)]
pub struct Cell {
    pub format: u32,
    pub w: i32,
    pub h: i32,
    layout: [u32; 4],
    pub key: u32,
    pub bits: usize,
    owner: usize,
}
const _: () = {
    assert!(std::mem::offset_of!(Screen, bits) == 0x80);
    assert!(std::mem::offset_of!(Screen, zx) == 0xb8);
    assert!(size_of::<Cell>() == 40);
};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Rect {
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
}
impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self {
            l: x,
            t: y,
            r: x + w,
            b: y + h,
        }
    }
    pub fn intersect(self, o: Self) -> Self {
        Self {
            l: self.l.max(o.l),
            t: self.t.max(o.t),
            r: self.r.min(o.r),
            b: self.b.min(o.b),
        }
    }
    pub fn at(self, x: i32, y: i32) -> Option<Self> {
        if self.empty() {
            return None;
        }
        Some(Self {
            l: x,
            t: y,
            r: x.checked_add(self.r.checked_sub(self.l)?)?,
            b: y.checked_add(self.b.checked_sub(self.t)?)?,
        })
    }
    pub fn empty(self) -> bool {
        self.l >= self.r || self.t >= self.b
    }
}
impl Screen {
    pub fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.w, self.h)
    }
    pub fn view(&self) -> Rect {
        Rect::new(
            self.sx,
            self.sy,
            self.vw * 100 / self.zx.max(1),
            self.vh * 100 / self.zy.max(1),
        )
    }
}

pub struct Draw<'a> {
    pub x: i32,
    pub y: i32,
    pub cell: &'a Cell,
    pub src: Option<Rect>,
    pub flags: u32,
    pub alpha: Option<i32>,
    pub level: i32,
    pub tint: u32,
}

pub struct Canvas {
    pub backend: crate::present::Backend,
    buttons: HashMap<String, Vec<u8>>,
    pub face: [u16; 32],
    pub translations: aoi_assets::context::Table,
    pub resources: HashMap<usize, String>,
    pub pending: HashMap<usize, crate::rich::Line>,
    pub labels: HashMap<usize, crate::text::Label>,
    pub handle: usize,
    pub width: usize,

    depth: usize,
    pub native: Vec<u32>,
    pub hd: Vec<u32>,
    pub textures: crate::cache::Cache,
    pub dump: Option<PathBuf>,
    pub frame: usize,
    pub last_view: Rect,
    pub capture: usize,
}
impl Canvas {
    pub unsafe fn new(handle: usize, s: Screen, dir: PathBuf) -> Option<Self> {
        let mut bitmap = BITMAP::default();
        unsafe {
            GetObjectW(
                s.bitmap as _,
                size_of::<BITMAP>() as i32,
                (&mut bitmap as *mut BITMAP).cast(),
            );
        }
        let depth = bitmap.bmBitsPixel as usize;
        if !matches!(depth, 16 | 24 | 32)
            || bitmap.bmBits as usize != s.bits
            || s.bits == 0
            || s.w <= 0
            || s.h <= 0
            || s.w > 4096
            || s.h > 4096
        {
            return None;
        }
        let width = s.w as usize;
        let height = s.h as usize;
        let budget = std::env::var("MODERN_AOI_CACHE_MB")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .and_then(|mb| mb.checked_mul(1024 * 1024))
            .unwrap_or(256 * 1024 * 1024);
        let textures = crate::cache::Cache::open(&dir, budget).ok()?;
        let mut face = [0; 32];
        let name = std::env::var("MODERN_AOI_FONT").unwrap_or_else(|_| "Source Han Sans".into());
        for (dst, ch) in face[..31].iter_mut().zip(name.encode_utf16()) {
            *dst = ch;
        }
        let translations = crate::text::translations();
        Some(Self {
            backend: crate::present::Backend::new(),
            buttons: crate::text::buttons(&translations, &face),
            face,
            handle,
            width,
            depth,
            native: vec![0; width * height],
            hd: vec![0xff000000; 4 * width * height],
            textures,
            resources: HashMap::new(),
            pending: HashMap::new(),
            labels: HashMap::new(),
            translations,
            dump: std::env::var_os("MODERN_AOI_DUMP_DIR").map(PathBuf::from),
            frame: 0,
            last_view: Rect::default(),
            capture: std::env::var("MODERN_AOI_DUMP_FRAME")
                .ok()
                .and_then(|n| n.parse().ok())
                .unwrap_or(1),
        })
    }

    // ADM owns this top-down DIB. Never retain a slice across a native call.
    pub unsafe fn pixel(&self, s: Screen, i: usize) -> u32 {
        unsafe {
            match self.depth {
                32 => *((s.bits as *const u32).add(i)) & 0xffffff,
                24 => {
                    let p = (s.bits as *const u8).add(3 * i);
                    u32::from_le_bytes([*p, *p.add(1), *p.add(2), 0])
                }
                _ => hd::rgb555(*(s.bits as *const u16).add(i)),
            }
        }
    }

    // Reconcile direct GDI writes and native effects before another overlay
    // or presentation. Preserve HD subpixels where the DIB has not changed.
    pub unsafe fn sync(&mut self, s: Screen, area: Rect, force: bool) {
        unsafe {
            GdiFlush();
        }
        let a = area.intersect(s.bounds());
        if a.empty() {
            return;
        }
        let mut changed = 0;
        for y in a.t as usize..a.b as usize {
            for x in a.l as usize..a.r as usize {
                let i = y * self.width + x;
                let p = unsafe { self.pixel(s, i) };
                if force || self.native[i] != p {
                    changed += 1;
                    self.native[i] = p;
                    let j = 4 * y * self.width + 2 * x;
                    let color = p | 0xff000000;
                    self.hd[j] = color;
                    self.hd[j + 1] = color;
                    self.hd[j + 2 * self.width] = color;
                    self.hd[j + 2 * self.width + 1] = color;
                }
            }
        }
        crate::diag::add("fallback_1x_pixels", changed);
    }

    // AGS copies a dirty subrectangle of a viewport-sized page.
    // Re-identify that page from the current DIB, never from a retained
    // Screen pointer. A redraw, deletion or handle reuse needs no invalidation.
    pub unsafe fn replace_background(
        &mut self,
        root: Screen,
        dst: Rect,
        src: Screen,
        rect: Rect,
    ) -> bool {
        let (w, h) = (root.vw, root.vh);
        if w <= 0
            || h <= 0
            || w > root.w
            || h > root.h
            || rect.l < 0
            || rect.t < 0
            || rect.r > src.w
            || rect.b > src.h
        {
            return false;
        }
        let area = dst.intersect(root.bounds());
        if area.empty() {
            return false;
        }
        let full = rect.r - rect.l == w
            && rect.b - rect.t == h
            && dst.l >= 0
            && dst.t >= 0
            && dst.r <= root.w
            && dst.b <= root.h;
        let (left, top) = if full {
            (rect.l, rect.t)
        } else {
            (rect.l / w * w, rect.t / h * h)
        };
        if src.w - left < w || src.h - top < h || rect.r - left > w || rect.b - top > h {
            return false;
        }
        if !full {
            let mut bm = BITMAP::default();
            unsafe {
                GetObjectW(
                    src.bitmap as _,
                    size_of::<BITMAP>() as i32,
                    (&mut bm as *mut BITMAP).cast(),
                );
            }
            if src.w > 4096
                || src.h > 4096
                || src.bits == 0
                || bm.bmBits as usize != src.bits
                || bm.bmWidth != src.w
                || bm.bmHeight != src.h
                || bm.bmBitsPixel as usize != self.depth
                || bm.bmWidthBytes as usize != src.w as usize * (self.depth / 8)
            {
                return false;
            }
        }
        let mut words = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            for x in 0..w {
                let rgb = if full {
                    self.native[(dst.t + y) as usize * self.width + (dst.l + x) as usize]
                } else {
                    unsafe { self.pixel(src, ((top + y) * src.w + left + x) as usize) }
                };
                let p = (((rgb >> 9) & 0x7c00) | ((rgb >> 6) & 0x3e0) | ((rgb >> 3) & 31)) as u16;
                if hd::rgb555(p) != rgb {
                    return false;
                }
                words.push(p);
            }
        }
        let (w, h) = (w as usize, h as usize);
        let name = hd::texture_name(w, h, &words);
        let Some(img) = self.textures.get(&name, 2 * w, 2 * h) else {
            return false;
        };
        crate::diag::count("hd_hit_by_crc");
        if full {
            crate::trace(format_args!("BuiltScreen {name}"));
        }
        let mut written = 0;
        for y in area.t..area.b {
            let v = (rect.t - top + (y - dst.t)) as usize;
            for x in area.l..area.r {
                let u = (rect.l - left + (x - dst.l)) as usize;
                if !full
                    && self.native[y as usize * self.width + x as usize]
                        != hd::rgb555(words[v * w + u])
                {
                    continue;
                }
                written += 1;
                for oy in 0..2 {
                    let j = (2 * y as usize + oy) * 2 * self.width + 2 * x as usize;
                    for ox in 0..2 {
                        let [r, g, b, _] =
                            img.get_pixel((2 * u + ox) as u32, (2 * v + oy) as u32).0;
                        self.hd[j + ox] = u32::from_be_bytes([255, r, g, b]);
                    }
                }
            }
        }
        crate::diag::built(full, written);
        written > 0
    }

    // MoveScreen performs a same-DIB BitBlt. Mirror the copy, including
    // off-viewport source quadrants, without flattening HD detail.
    pub unsafe fn transfer(
        &mut self,
        s: Screen,
        x: i32,
        y: i32,
        src: Rect,
        call: impl FnOnce() -> i32,
    ) -> i32 {
        let dx = x - src.l;
        let dy = y - src.t;
        let mut dest = src.intersect(s.bounds());
        dest.l += dx;
        dest.r += dx;
        dest.t += dy;
        dest.b += dy;
        dest = dest.intersect(s.clip).intersect(s.bounds());
        if dest.empty() {
            return call();
        }
        let source = Rect::new(dest.l - dx, dest.t - dy, dest.r - dest.l, dest.b - dest.t);
        unsafe { self.sync(s, source, false) }
        let result = call();
        if result != 0 {
            // Bottom-up for overlapping downward copies. copy_within handles X.
            for line in 0..(dest.b - dest.t) {
                let y = if dy > 0 {
                    dest.b - 1 - line
                } else {
                    dest.t + line
                };
                let from = (y - dy) as usize * self.width + source.l as usize;
                let to = y as usize * self.width + dest.l as usize;
                let count = (dest.r - dest.l) as usize;
                self.native.copy_within(from..from + count, to);
                for sub in 0..2 {
                    let a = ((y - dy) as usize * 2 + sub) * 2 * self.width + source.l as usize * 2;
                    let b = (y as usize * 2 + sub) * 2 * self.width + dest.l as usize * 2;
                    self.hd.copy_within(a..a + count * 2, b);
                }
            }
        }
        result
    }

    pub fn invalidate_cell(&mut self, bits: usize) {
        self.resources.remove(&bits);
        self.pending.remove(&bits);
        self.labels.remove(&bits);
    }

    pub unsafe fn draw(&mut self, s: Screen, d: Draw, call: impl FnOnce() -> i32) -> i32 {
        let c = d.cell;
        if c.format != 15
            || c.w <= 0
            || c.h <= 0
            || c.bits == 0
            || c.w > 16_777_216 / c.h
            || d.alpha.is_some_and(|a| !(0..=16).contains(&a))
            || !(0..=16).contains(&d.level)
        {
            return call();
        }
        let bounds = Rect::new(0, 0, c.w, c.h);
        let req = d.src.unwrap_or(bounds);
        let src = req.intersect(bounds);
        let dst = Rect::new(
            d.x + src.l - req.l,
            d.y + src.t - req.t,
            src.r - src.l,
            src.b - src.t,
        );
        let area = dst.intersect(s.clip).intersect(s.bounds());
        if area.empty() {
            return call();
        }
        let w = c.w as usize;
        let h = c.h as usize;
        let pixels = unsafe { slice::from_raw_parts(c.bits as *const u16, w * h) };
        // Never redirect an unknown named request to unrelated, identical artwork.
        let path = self.resources.get(&c.bits);
        let named = path.is_some();
        let file = match path {
            Some(key) => self.textures.indexed(key, w, h).map(str::to_owned),
            None => Some(hd::texture_name(w, h, pixels)),
        };
        let texture = file
            .as_ref()
            .and_then(|name| self.textures.get(name, w * 2, h * 2));
        let name = file.or_else(|| path.cloned()).unwrap_or_default();
        if let Some(run) = self.pending.remove(&c.bits)
            && let Some(label) = crate::text::run_label(c, pixels, &name, &self.face, &run)
        {
            self.labels.insert(c.bits, label);
            crate::diag::count("glyph_labels");
        }
        let label = self.labels.get(&c.bits).is_some_and(|l| l.stamp == name);
        if texture.is_some() || label {
            unsafe { self.sync(s, area, false) }
        }
        let result = call();
        if result == 0 {
            return result;
        }
        let Some(img) = (if label {
            Some(&self.labels[&c.bits].image)
        } else {
            texture.as_deref()
        }) else {
            crate::diag::count("hd_miss");
            crate::diag::miss(&name);
            // A native sprite can overwrite a replacement with identical RGB.
            unsafe {
                self.sync_native_sprite(s, area, src, dst, &d, pixels);
            }
            return result;
        };
        if !label {
            crate::diag::count(if named {
                "hd_hit_by_path"
            } else {
                "hd_hit_by_crc"
            });
        }
        crate::diag::count("hd_hit");
        let button = self.buttons.get(&name);
        let mut drawn = 0;
        let tint = hd::rgb555(d.tint as u16);
        for y in area.t..area.b {
            for x in area.l..area.r {
                let (u, v) = source(&d, src, dst, area, x, y);
                let overlay =
                    button.filter(|_| (28..142).contains(&u) && (8..39).contains(&(v % 45)));
                // Labels already carry the pre-ink opacity. Reading the
                // native glyph's bit 15 here would blend the panel twice.
                let p = if label || overlay.is_some() {
                    0
                } else {
                    pixels[v * w + u]
                };
                if overlay.is_none() && !label && keyed(p, d.flags) {
                    continue;
                }
                let i = y as usize * self.width + x as usize;
                drawn += 1;
                self.native[i] = unsafe { self.pixel(s, i) };
                for oy in 0..2 {
                    for ox in 0..2 {
                        let tx = u * 2 + (ox ^ usize::from(d.flags & 0x10000000 != 0));
                        let ty = v * 2 + (oy ^ usize::from(d.flags & 0x20000000 != 0));
                        let j = (2 * y as usize + oy) * 2 * self.width + 2 * x as usize + ox;
                        let [r, g, b, a] = img.get_pixel(tx as u32, ty as u32).0;
                        let color = if let Some(mask) = overlay {
                            let sample =
                                |sx| u32::from_be_bytes(img.get_pixel(sx, ty as u32).0) >> 8;
                            let bg = mix(sample(55), sample(284), tx as u32 - 55, 229);
                            let ink = if ty < 90 { 0x321806 } else { 0xc8f5ff };
                            mix(bg, ink, mask[(ty % 90) * 340 + tx] as u32, 255)
                        } else {
                            u32::from_be_bytes([0, r, g, b])
                        };
                        let base = self.hd[j];
                        let value = if let Some(alpha) = d.alpha
                            && p & 0x8000 != 0
                        {
                            mix(base, color, (d.level * alpha) as u32, 256)
                        } else if d.level == 16 {
                            if p & 0x8000 != 0 {
                                half(color) + half(base)
                            } else {
                                color
                            }
                        } else {
                            mix(
                                tint,
                                if p & 0x8000 != 0 { half(color) } else { color },
                                d.level as u32,
                                16,
                            )
                        };
                        self.hd[j] = 0xff000000
                            | if a == 255 {
                                value
                            } else {
                                mix(base, value, a as u32, 255)
                            };
                    }
                }
            }
        }
        crate::diag::add("hd_2x_pixels", drawn);
        result
    }
    unsafe fn sync_native_sprite(
        &mut self,
        s: Screen,
        area: Rect,
        src: Rect,
        dst: Rect,
        d: &Draw,
        pixels: &[u16],
    ) {
        for y in area.t..area.b {
            for x in area.l..area.r {
                let (u, v) = source(d, src, dst, area, x, y);
                if !keyed(pixels[v * d.cell.w as usize + u], d.flags) {
                    let i = y as usize * self.width + x as usize;
                    self.native[i] = 0xffffffff;
                }
            }
        }
        unsafe { self.sync(s, area, false) }
    }
}

fn keyed(p: u16, flags: u32) -> bool {
    flags & 0x80000000 == 0 && p & 0x7fff == flags as u16
}
fn half(c: u32) -> u32 {
    (c >> 1) & 0x7f7f7f
}
pub fn mix(a: u32, b: u32, n: u32, total: u32) -> u32 {
    let channel = |shift: u32| {
        ((((a >> shift) & 255) * (total - n) + ((b >> shift) & 255) * n) / total) << shift
    };
    channel(16) | channel(8) | channel(0)
}
fn source(d: &Draw, src: Rect, dst: Rect, area: Rect, x: i32, y: i32) -> (usize, usize) {
    // ADM anchors a reversed axis at the end of the *clipped* span.
    let u = src.l
        + if d.flags & 0x10000000 != 0 {
            area.r - 1 - x
        } else {
            x - dst.l
        };
    let v = src.t
        + if d.flags & 0x20000000 != 0 {
            area.b - 1 - y
        } else {
            y - dst.t
        };
    (u as usize, v as usize)
}
