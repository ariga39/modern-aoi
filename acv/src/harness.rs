//! Opt-in headless and agent-friendly test harness for ACV titles.
//! Inactive unless MODERN_AOI_HARNESS or MODERN_AOI_HEADLESS is configured.
use crate::{com, config, diagnostics, log, script, window};
use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    sync::{
        Condvar, LazyLock, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use windows::Win32::Graphics::Direct3D9::{D3DDECLTYPE, D3DVERTEXELEMENT9};
use windows_numerics::Matrix4x4;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::WindowsAndMessaging::*,
};

pub fn enabled() -> bool {
    config::get().harness.is_some()
}
pub fn headless() -> bool {
    config::get().headless
}
pub fn active() -> bool {
    enabled() || headless()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TexMeta {
    Text {
        text: String,
        tag: String,
    },
    Asset {
        path: Option<String>,
        crc: u32,
        size: [u32; 2],
        tile: [u32; 4],
    },
    Unknown {
        size: [u32; 2],
        side: u32,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextScope {
    pub text: String,
    pub tag: String,
}

std::thread_local! {
    static TEXT_SCOPE: std::cell::RefCell<Option<TextScope>> = const { std::cell::RefCell::new(None) };
}

pub fn text_scope<T>(rendered: &str, call: impl FnOnce() -> T) -> T {
    if !enabled() {
        return call();
    }
    let (tag, body) = crate::text::split(rendered);
    let prev = TEXT_SCOPE.replace(Some(TextScope {
        text: body.to_owned(),
        tag: tag.to_owned(),
    }));
    let out = call();
    TEXT_SCOPE.replace(prev);
    out
}

pub fn current_text() -> Option<TextScope> {
    if !enabled() {
        return None;
    }
    if crate::dialogue::piece_mode() {
        let ch = crate::dialogue::piece_char()?;
        let mut ts = TEXT_SCOPE.with_borrow(Clone::clone)?;
        ts.text = ch.to_string();
        Some(ts)
    } else {
        TEXT_SCOPE.take()
    }
}
#[derive(Clone, Debug, Default)]
struct Catalog {
    entries: HashMap<String, (String, Option<String>)>,
    tile_sizes: HashMap<String, Vec<[u32; 2]>>,
}

impl Catalog {
    fn load(path: &Path) -> Self {
        let mut catalog = Self::default();
        let Ok(content) = fs::read_to_string(path) else {
            return catalog;
        };
        for line in content.lines() {
            let line = line.trim_end_matches('\r');
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let parts: Vec<_> = line.split('\t').collect();
            if parts.len() < 2 || parts[0] == "key" {
                continue;
            }
            let key = parts[0].replace('\\', "/").to_lowercase();
            let role = parts[1].trim().to_owned();
            let desc = parts
                .get(2)
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned);
            if !key.is_empty() && !role.is_empty() {
                if let Some((asset, coords)) = key.rsplit_once('#')
                    && let Ok([x, y, w, h]) =
                        <[&str; 4]>::try_from(coords.split(',').collect::<Vec<_>>())
                    && let [Ok(x), Ok(y), Ok(w), Ok(h)] = [x, y, w, h].map(str::parse::<u32>)
                {
                    catalog
                        .tile_sizes
                        .entry(format!("{asset}#{x},{y}"))
                        .or_default()
                        .push([w, h]);
                }
                catalog.entries.insert(key, (role, desc));
            }
        }
        catalog
    }

    fn classify(&self, path: Option<&str>, crc: u32, tile: [u32; 4]) -> (String, Option<String>) {
        if let Some(p) = path {
            let norm = p.replace('\\', "/").to_lowercase();
            let [x0, y0, x1, y1] = tile;
            let w = x1.saturating_sub(x0);
            let h = y1.saturating_sub(y0);
            let origin = format!("{norm}#{x0},{y0}");
            if let Some(sizes) = self.tile_sizes.get(&origin) {
                // AGF storage can include padding outside the sampled frame.
                // Exact dimensions win, then the nearest size at this origin.
                if let Some([tw, th]) = sizes
                    .iter()
                    .copied()
                    .filter(|[tw, th]| tw.abs_diff(w) <= 4 && th.abs_diff(h) <= 4)
                    .min_by_key(|[tw, th]| (tw.abs_diff(w) + th.abs_diff(h), *tw, *th))
                    && let Some(v) = self.entries.get(&format!("{origin},{tw},{th}"))
                {
                    return v.clone();
                }
            }
            if let Some(v) = self.entries.get(&norm) {
                return v.clone();
            }
            if let Some(leaf) = norm.rsplit('/').next()
                && let Some(v) = self.entries.get(leaf)
            {
                return v.clone();
            }
        }
        if crc != 0 {
            let crc_key = format!("{crc:08x}");
            if let Some(v) = self.entries.get(&crc_key) {
                return v.clone();
            }
        }
        (default_role(path).to_owned(), None)
    }
}

pub fn default_role(path: Option<&str>) -> &'static str {
    let Some(p) = path else {
        return "image";
    };
    let norm = p.replace('\\', "/").to_lowercase();
    let prefix = norm.split('/').next().unwrap_or("");
    match prefix {
        "kao" => "face",
        "std" => "portrait",
        "ev" => "event_cg",
        "sam" => "event_thumb",
        "bg" => "bg",
        "chipa" | "chipb" | "ui" | "sys" => "ui",
        "build" | "unit" => "sprite",
        _ => "image",
    }
}

pub fn is_art_role(role: &str) -> bool {
    matches!(
        role,
        "face" | "portrait" | "event_cg" | "event_thumb" | "bg"
    )
}

static CATALOG: OnceLock<Catalog> = OnceLock::new();
fn catalog() -> &'static Catalog {
    CATALOG.get_or_init(|| {
        config::get()
            .asset_catalog
            .as_deref()
            .map(Catalog::load)
            .unwrap_or_default()
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VertexLayout {
    pub pos_offset: Option<usize>,
    pub transformed: bool,
    color_stream: usize,
    uv_stream: usize,
    pub color_offset: Option<usize>,
    pub uv_offset: Option<usize>,
}

impl VertexLayout {
    pub fn from_fvf(fvf: u32) -> Self {
        let mut off = 0usize;
        let mut layout = Self::default();
        match fvf & 0x000E {
            0x0002 => {
                // D3DFVF_XYZ
                layout.pos_offset = Some(off);
                layout.transformed = false;
                off += 12;
            }
            0x0004 => {
                // D3DFVF_XYZRHW
                layout.pos_offset = Some(off);
                layout.transformed = true;
                off += 16;
            }
            0x0006 => {
                layout.pos_offset = Some(off);
                off += 16;
            }
            0x0008 => {
                layout.pos_offset = Some(off);
                off += 20;
            }
            _ => {}
        }
        if fvf & 0x0010 != 0 {
            off += 12; // D3DFVF_NORMAL
        }
        if fvf & 0x0020 != 0 {
            off += 4; // D3DFVF_PSIZE
        }
        if fvf & 0x0040 != 0 {
            layout.color_offset = Some(off); // D3DFVF_DIFFUSE
            off += 4;
        }
        if fvf & 0x0080 != 0 {
            off += 4; // D3DFVF_SPECULAR
        }
        if (fvf & 0x0F00) != 0 {
            layout.uv_offset = Some(off); // D3DFVF_TEX1..
        }
        layout
    }

    pub fn from_elements(elems: &[D3DVERTEXELEMENT9]) -> Self {
        let mut layout = Self::default();
        for e in elems {
            if e.Stream == 0xFF || e.Type == 17 {
                // D3DDECL_END / D3DDECLTYPE_UNUSED
                break;
            }

            let off = usize::from(e.Offset);
            match (e.Usage, e.UsageIndex) {
                (0, 0) if e.Stream == 0 && matches!(e.Type, 2 | 3) => {
                    // D3DDECLUSAGE_POSITION
                    layout.pos_offset = Some(off);
                    layout.transformed = false;
                }
                (9, 0) if e.Stream == 0 && e.Type == 3 => {
                    // D3DDECLUSAGE_POSITIONT
                    layout.pos_offset = Some(off);
                    layout.transformed = true;
                }
                (10, 0) if e.Type == D3DDECLTYPE(4).0 as u8 => {
                    // D3DDECLUSAGE_COLOR, D3DDECLTYPE_D3DCOLOR
                    layout.color_stream = e.Stream as usize;
                    layout.color_offset = Some(off);
                }
                (5, 0) if matches!(e.Type, 1..=3) => {
                    // D3DDECLUSAGE_TEXCOORD
                    layout.uv_stream = e.Stream as usize;
                    layout.uv_offset = Some(off);
                }
                _ => {}
            }
        }
        layout
    }
}

fn identity() -> Matrix4x4 {
    Matrix4x4 {
        M11: 1.0,
        M22: 1.0,
        M33: 1.0,
        M44: 1.0,
        ..Default::default()
    }
}

fn mat_mul(a: Matrix4x4, b: Matrix4x4) -> Matrix4x4 {
    let rows_a = [
        [a.M11, a.M12, a.M13, a.M14],
        [a.M21, a.M22, a.M23, a.M24],
        [a.M31, a.M32, a.M33, a.M34],
        [a.M41, a.M42, a.M43, a.M44],
    ];
    let rows_b = [
        [b.M11, b.M12, b.M13, b.M14],
        [b.M21, b.M22, b.M23, b.M24],
        [b.M31, b.M32, b.M33, b.M34],
        [b.M41, b.M42, b.M43, b.M44],
    ];
    let mut r = [[0.0f32; 4]; 4];
    for i in 0..4 {
        for j in 0..4 {
            r[i][j] = rows_a[i][0] * rows_b[0][j]
                + rows_a[i][1] * rows_b[1][j]
                + rows_a[i][2] * rows_b[2][j]
                + rows_a[i][3] * rows_b[3][j];
        }
    }
    Matrix4x4 {
        M11: r[0][0],
        M12: r[0][1],
        M13: r[0][2],
        M14: r[0][3],
        M21: r[1][0],
        M22: r[1][1],
        M23: r[1][2],
        M24: r[1][3],
        M31: r[2][0],
        M32: r[2][1],
        M33: r[2][2],
        M34: r[2][3],
        M41: r[3][0],
        M42: r[3][1],
        M43: r[3][2],
        M44: r[3][3],
    }
}

fn transform_point(m: Matrix4x4, x: f32, y: f32, z: f32) -> (f32, f32, f32) {
    let cx = x * m.M11 + y * m.M21 + z * m.M31 + m.M41;
    let cy = x * m.M12 + y * m.M22 + z * m.M32 + m.M42;
    let cw = x * m.M14 + y * m.M24 + z * m.M34 + m.M44;
    (cx, cy, cw)
}

fn read_f32(bytes: &[u8], off: usize) -> Option<f32> {
    Some(f32::from_le_bytes(
        bytes.get(off..off + 4)?.try_into().ok()?,
    ))
}

fn read_u32(bytes: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(off..off + 4)?.try_into().ok()?,
    ))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Element {
    pub kind: String,
    pub role: String,
    pub asset: Option<String>,
    pub crc: Option<u32>,
    pub tile: Option<[u32; 4]>,
    pub desc: Option<String>,
    pub text: Option<String>,
    pub tag: Option<String>,
    pub rect: [i32; 4],
    pub color: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Popup {
    pub title: String,
    pub text: String,
    pub flags: u32,
    pub response: i32,
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub frame: u64,
    pub size: [u32; 2],
    /// Present only for frames containing visible, tagged dialogue.
    pub script: String,
    /// Engine context can outlive the dialogue (e.g. after returning to menus).
    pub last_script: String,
    pub elements: Vec<Element>,
    pub popups: Vec<Popup>,
}

type Pixels = ([u32; 2], Vec<u8>);
struct ScreenshotReq {
    id: u64,
    mask_art: bool,
    result: Option<Result<Pixels, &'static str>>,
    frame: u64,
}

struct DrawState {
    world: Matrix4x4,
    view: Matrix4x4,
    proj: Matrix4x4,
    viewport: [f32; 4],
    size: [u32; 2],
    texture_factor: u32,
    layout: VertexLayout,
    bound_tex: Option<(TexMeta, u32)>,
    streams: [Stream; 16],
    vb_shadows: HashMap<u32, Vec<u8>>,
    current: Vec<Element>,
    last: Snapshot,
    stable: Stability,
    popups: Vec<Popup>,
    recovery: Recovery,
    screenshot: Option<ScreenshotReq>,
    mask_active: bool,
    mask_failed: bool,
}

impl Default for DrawState {
    fn default() -> Self {
        Self {
            world: identity(),
            view: identity(),
            proj: identity(),
            viewport: [0.0, 0.0, 1280.0, 720.0],
            size: [1280, 720],
            texture_factor: 0xFFFF_FFFF,
            layout: VertexLayout::default(),
            bound_tex: None,
            streams: Default::default(),
            vb_shadows: HashMap::new(),
            current: Vec::new(),
            last: Snapshot::default(),
            stable: Stability::default(),
            popups: Vec::new(),
            recovery: Recovery::Ready,
            screenshot: None,
            mask_active: false,
            mask_failed: false,
        }
    }
}

static STATE: LazyLock<(Mutex<DrawState>, Condvar)> =
    LazyLock::new(|| (Mutex::new(DrawState::default()), Condvar::new()));
static FRAME_COUNT: AtomicU64 = AtomicU64::new(0);
static HWND_ATOM: AtomicU32 = AtomicU32::new(0);
static CURSOR: Mutex<(i32, i32)> = Mutex::new((0, 0));
static KEY_DOWN: [AtomicBool; 256] = [const { AtomicBool::new(false) }; 256];
static KEY_EDGE: [AtomicBool; 256] = [const { AtomicBool::new(false) }; 256];
static POPUP_DEFAULT: AtomicI32 = AtomicI32::new(0);
static STARTED: OnceLock<()> = OnceLock::new();

pub fn set_window(hwnd: u32, size: [u32; 2]) {
    HWND_ATOM.store(hwnd, Ordering::Relaxed);
    if active() {
        let mut s = STATE.0.lock().unwrap();
        s.size = size;
        s.viewport = [0.0, 0.0, size[0] as f32, size[1] as f32];
    }
}

pub fn hwnd() -> u32 {
    HWND_ATOM.load(Ordering::Relaxed)
}

pub fn cursor() -> (i32, i32) {
    *CURSOR.lock().unwrap()
}

pub fn set_cursor(x: i32, y: i32) {
    *CURSOR.lock().unwrap() = (x, y);
}

pub fn key_state(vk: i32, consume_edge: bool) -> i16 {
    let Ok(idx) = usize::try_from(vk) else {
        return 0;
    };
    if idx >= 256 {
        return 0;
    }
    let down = KEY_DOWN[idx].load(Ordering::Relaxed);
    let edge = consume_edge && KEY_EDGE[idx].swap(false, Ordering::AcqRel);
    let mut val = 0u16;
    if down {
        val |= 0x8000;
    }
    if edge {
        val |= 0x0001;
    }
    val as i16
}

pub fn record_popup(title: String, text: String, flags: u32) -> i32 {
    let override_resp = POPUP_DEFAULT.load(Ordering::Relaxed);
    let response = if override_resp > 0 {
        override_resp
    } else {
        match flags & 0xF {
            4 | 3 => 6, // MB_YESNO / MB_YESNOCANCEL -> IDYES
            _ => 1,     // IDOK
        }
    };
    log(format_args!(
        "harness_popup\tflags={flags:x}\tresp={response}\ttitle={title}\ttext={text}"
    ));
    let mut s = STATE.0.lock().unwrap();
    if s.popups.len() >= 32 {
        s.popups.remove(0);
    }
    s.popups.push(Popup {
        title,
        text,
        flags,
        response,
    });
    STATE.1.notify_all();
    response
}

pub fn set_transform(kind: u32, m: Matrix4x4) {
    if !enabled() {
        return;
    }
    let mut s = STATE.0.lock().unwrap();
    match kind {
        2 => s.view = m,    // D3DTS_VIEW
        3 => s.proj = m,    // D3DTS_PROJECTION
        256 => s.world = m, // D3DTS_WORLD
        _ => {}
    }
}

pub fn set_viewport(x: u32, y: u32, w: u32, h: u32) {
    if !enabled() {
        return;
    }
    let mut s = STATE.0.lock().unwrap();
    s.viewport = [x as f32, y as f32, w as f32, h as f32];
}

pub fn set_texture_factor(color: u32) {
    if !enabled() {
        return;
    }
    STATE.0.lock().unwrap().texture_factor = color;
}

pub fn set_layout(layout: VertexLayout) {
    STATE.0.lock().unwrap().layout = layout;
}

pub fn set_texture(stage: u32, meta: Option<(TexMeta, u32)>) {
    if !enabled() || stage != 0 {
        return;
    }
    STATE.0.lock().unwrap().bound_tex = meta;
}

pub fn should_mask_bound() -> bool {
    if !enabled() {
        return false;
    }
    let s = STATE.0.lock().unwrap();
    if !s.mask_active {
        return false;
    }
    let Some((
        TexMeta::Asset {
            path, crc, tile, ..
        },
        _,
    )) = &s.bound_tex
    else {
        return false;
    };
    is_art_role(default_role(path.as_deref()))
        || is_art_role(&catalog().classify(path.as_deref(), *crc, *tile).0)
}

pub fn vb_write(vb: u32, offset: usize, data: &[u8]) {
    if !enabled() {
        return;
    }
    let mut s = STATE.0.lock().unwrap();
    let buf = s.vb_shadows.entry(vb).or_default();
    let end = offset.saturating_add(data.len());
    if buf.len() < end && end <= (16 << 20) {
        buf.resize(end, 0);
    }
    if end <= buf.len() {
        buf[offset..end].copy_from_slice(data);
    }
}

pub fn vb_remove(vb: u32) {
    if !enabled() {
        return;
    }
    let mut s = STATE.0.lock().unwrap();
    s.vb_shadows.remove(&vb);
    for stream in &mut s.streams {
        if stream.vb == vb {
            *stream = Stream::default();
        }
    }
}

pub fn set_stream_source(stream: u32, vb: u32, offset: u32, stride: u32) {
    if enabled() && stream < 16 {
        STATE.0.lock().unwrap().streams[stream as usize] = Stream {
            vb,
            offset: offset as usize,
            stride: stride as usize,
        };
    }
}

#[derive(Default, Clone, Copy)]
struct Stream {
    vb: u32,
    offset: usize,
    stride: usize,
}

impl DrawState {
    fn vertex(&self, stream: usize, index: usize) -> Option<&[u8]> {
        let Stream { vb, offset, stride } = *self.streams.get(stream)?;
        let start = offset.checked_add(index.checked_mul(stride)?)?;
        self.vb_shadows
            .get(&vb)?
            .get(start..start.checked_add(stride)?)
    }
}

fn project_vertices(
    s: &DrawState,
    bytes: &[u8],
    stride: usize,
    base_vertex: usize,
    count: usize,
) -> Option<([i32; 4], Option<[f32; 4]>, u32)> {
    let pos_off = s.layout.pos_offset?;
    if stride < pos_off + 12 || count == 0 {
        return None;
    }
    let mvp = mat_mul(mat_mul(s.world, s.view), s.proj);
    let [vx, vy, vw, vh] = s.viewport;
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut min_u = f32::INFINITY;
    let mut min_v = f32::INFINITY;
    let mut max_u = f32::NEG_INFINITY;
    let mut max_v = f32::NEG_INFINITY;
    let mut color = s.texture_factor;
    let mut got_color = false;
    let sample = count.min(64);
    for i in 0..sample {
        let start = base_vertex.checked_add(i)?.checked_mul(stride)?;
        let v = bytes.get(start..start.checked_add(stride)?)?;
        let px = read_f32(v, pos_off)?;
        let py = read_f32(v, pos_off + 4)?;
        let pz = read_f32(v, pos_off + 8)?;
        let (sx, sy) = if s.layout.transformed {
            (px, py)
        } else {
            let (cx, cy, cw) = transform_point(mvp, px, py, pz);
            if cw.abs() < 1e-6 {
                continue;
            }
            let nx = cx / cw;
            let ny = cy / cw;
            (vx + (nx + 1.0) * 0.5 * vw, vy + (1.0 - ny) * 0.5 * vh)
        };
        if sx.is_finite() && sy.is_finite() {
            min_x = min_x.min(sx);
            min_y = min_y.min(sy);
            max_x = max_x.max(sx);
            max_y = max_y.max(sy);
        }
        let attribute = |stream| {
            if stream == 0 {
                Some(v)
            } else {
                s.vertex(stream, base_vertex + i)
            }
        };
        if !got_color
            && let Some(coff) = s.layout.color_offset
            && let Some(c) = attribute(s.layout.color_stream).and_then(|a| read_u32(a, coff))
        {
            color = c;
            got_color = true;
        }
        if let Some(uoff) = s.layout.uv_offset
            && let Some(v) = attribute(s.layout.uv_stream)
            && let (Some(u), Some(vv)) = (read_f32(v, uoff), read_f32(v, uoff + 4))
            && u.is_finite()
            && vv.is_finite()
        {
            min_u = min_u.min(u);
            min_v = min_v.min(vv);
            max_u = max_u.max(u);
            max_v = max_v.max(vv);
        }
    }
    if !min_x.is_finite() || !max_x.is_finite() {
        return None;
    }
    // D3D9 raster edges lie half a pixel before the first pixel center.
    // ACV extends the leading edge slightly to avoid tile seams.
    let edge = |v: f32, limit: u32| (v + 0.51).floor().clamp(0., limit as f32) as i32;
    let rx = edge(min_x, s.size[0]);
    let ry = edge(min_y, s.size[1]);
    let rw = edge(max_x, s.size[0]) - rx;
    let rh = edge(max_y, s.size[1]) - ry;
    if rw <= 0 || rh <= 0 {
        return None;
    }
    let uv = (min_u.is_finite() && max_u.is_finite()).then_some([min_u, min_v, max_u, max_v]);
    Some(([rx, ry, rw, rh], uv, color))
}

fn push_element(s: &mut DrawState, rect: [i32; 4], uv: Option<[f32; 4]>, color: u32) {
    if s.current.len() >= 512 {
        return;
    }
    let Some((meta, side)) = s.bound_tex.clone() else {
        return;
    };
    let elem = match meta {
        TexMeta::Text { text, tag, .. } => Element {
            kind: "text".to_owned(),
            role: "text".to_owned(),
            asset: None,
            crc: None,
            tile: None,
            desc: None,
            text: Some(text),
            tag: (!tag.is_empty()).then_some(tag),
            rect,
            color,
        },
        TexMeta::Asset {
            path,
            crc,
            size,
            tile,
        } => {
            let effective_tile = if let Some([u0, v0, u1, v1]) = uv
                && side > 0
            {
                let px0 = tile[0].saturating_add((u0.clamp(0.0, 1.0) * side as f32).round() as u32);
                let py0 = tile[1].saturating_add((v0.clamp(0.0, 1.0) * side as f32).round() as u32);
                let px1 = tile[0]
                    .saturating_add((u1.clamp(0.0, 1.0) * side as f32).round() as u32)
                    .min(size[0])
                    .min(tile[2]);
                let py1 = tile[1]
                    .saturating_add((v1.clamp(0.0, 1.0) * side as f32).round() as u32)
                    .min(size[1])
                    .min(tile[3]);
                if px1 > px0 && py1 > py0 {
                    [px0, py0, px1, py1]
                } else {
                    tile
                }
            } else {
                tile
            };
            let (role, desc) = catalog().classify(path.as_deref(), crc, effective_tile);
            Element {
                kind: "image".to_owned(),
                role,
                asset: path,
                crc: (crc != 0).then_some(crc),
                tile: Some([
                    effective_tile[0],
                    effective_tile[1],
                    effective_tile[2].saturating_sub(effective_tile[0]),
                    effective_tile[3].saturating_sub(effective_tile[1]),
                ]),
                desc,
                text: None,
                tag: None,
                rect,
                color,
            }
        }
        TexMeta::Unknown { size, .. } => Element {
            kind: "image".to_owned(),
            role: "unknown".to_owned(),
            asset: None,
            crc: None,
            tile: Some([0, 0, size[0], size[1]]),
            desc: None,
            text: None,
            tag: None,
            rect,
            color,
        },
    };
    if elem.kind == "text"
        && let Some(prev) = s.current.last_mut()
        && prev.tag == elem.tag
        && prev.color == color
        && prev.rect[1] == rect[1]
        && prev.rect[3] == rect[3]
        && prev.rect[0] + prev.rect[2] == rect[0]
        && let (Some(line), Some(piece)) = (&mut prev.text, &elem.text)
        && piece.chars().count() == 1
    {
        line.push_str(piece);
        prev.rect[2] += rect[2];
        return;
    }
    s.current.push(elem);
}

pub fn record_draw_indexed(base_vertex: i32, min_vertex: u32, num_vertices: u32) {
    if !enabled() || num_vertices == 0 {
        return;
    }
    let mut s = STATE.0.lock().unwrap();
    let Stream { vb, offset, stride } = s.streams[0];
    let Some(base) = usize::try_from(base_vertex.saturating_add(min_vertex as i32)).ok() else {
        return;
    };
    let projected = s.vb_shadows.get(&vb).and_then(|vb| {
        let slice = vb.get(offset..)?;
        project_vertices(&s, slice, stride, base, num_vertices as usize)
    });
    if let Some((rect, uv, color)) = projected {
        push_element(&mut s, rect, uv, color);
    }
}

pub fn record_draw_primitive(start_vertex: u32, prim_count: u32, kind: u32) {
    if !enabled() || prim_count == 0 {
        return;
    }
    let verts = match kind {
        4 => prim_count.saturating_mul(3),     // TRIANGLELIST
        5 | 6 => prim_count.saturating_add(2), // TRIANGLESTRIP / TRIANGLEFAN
        _ => return,
    };
    record_draw_indexed(0, start_vertex, verts);
}

pub unsafe fn record_draw_up(data: *const u8, stride: u32, min: u32, count: u32) {
    if !enabled() || data.is_null() || stride == 0 || count == 0 {
        return;
    }
    let n = (count as usize).min(64);
    let len = n.saturating_mul(stride as usize);
    if len == 0 || len > (1 << 20) {
        return;
    }
    let Some(offset) = min.checked_mul(stride).filter(|&v| v <= 1 << 24) else {
        return;
    };
    let bytes = unsafe { std::slice::from_raw_parts(data.add(offset as usize), len) };
    let mut s = STATE.0.lock().unwrap();
    if let Some((rect, uv, color)) = project_vertices(&s, bytes, stride as usize, 0, n) {
        push_element(&mut s, rect, uv, color);
    }
}

pub fn mask_failed() {
    STATE.0.lock().unwrap().mask_failed = true;
}

#[derive(PartialEq, Eq)]
enum Recovery {
    Ready,
    Lost,
    AwaitPresent,
}
pub fn lost() {
    let mut s = STATE.0.lock().unwrap();
    s.recovery = Recovery::Lost;
    s.mask_active = false;
    if let Some(req) = s.screenshot.as_mut() {
        req.result.get_or_insert(Err("device_lost"));
    }
    STATE.1.notify_all();
}
pub fn reset_ok() {
    let mut s = STATE.0.lock().unwrap();
    if s.recovery == Recovery::Lost {
        s.recovery = Recovery::AwaitPresent
    }
}
pub fn discard_frame() {
    if enabled() {
        STATE.0.lock().unwrap().current.clear();
    }
}

pub fn capture_requested() -> Option<u64> {
    if !enabled() {
        return None;
    }
    let s = STATE.0.lock().unwrap();
    let req = s.screenshot.as_ref()?;
    if req.result.is_some() {
        return None;
    }
    // ACV presents a cached frame between redraws. Never return an unmasked
    // cached frame when an art layer needs to be drawn again.
    if req.mask_art
        && (!s.mask_active
            || (s.current.is_empty() && s.last.elements.iter().any(|e| is_art_role(&e.role))))
    {
        return None;
    }
    Some(req.id)
}

fn dialogue_visible(elements: &[Element]) -> bool {
    elements.iter().any(|e| {
        e.text.as_ref().is_some_and(|s| !s.trim().is_empty())
            && e.tag
                .as_deref()
                .and_then(|tag| aoi_assets::dialogue_tag(&tag[..=tag.find(']')?]))
                .is_some()
    })
}

// Update on every Present. A sleeping IPC thread can miss intermediate frames.
#[derive(Default)]
struct Stability {
    elements_changed: u64,
    text_changed: u64,
}
impl Stability {
    fn observe(&mut self, frame: u64, previous: &[Element], next: &[Element]) {
        if previous == next {
            return;
        }
        self.elements_changed = frame;
        let text = |e: &&Element| e.text.is_some();
        if previous.iter().filter(text).ne(next.iter().filter(text)) {
            self.text_changed = frame;
        }
    }
    fn ready(
        &self,
        frame: u64,
        start: u64,
        frames: u64,
        after_change: bool,
        text_only: bool,
    ) -> bool {
        let last = if text_only {
            self.text_changed
        } else {
            self.elements_changed
        };
        let observed = if last > start {
            frame.saturating_sub(last) + 1
        } else {
            frame.saturating_sub(start)
        };
        (!after_change || last > start) && observed >= frames
    }
}

pub fn on_present(capture: Option<(u64, Option<Pixels>)>) {
    let frame = FRAME_COUNT.fetch_add(1, Ordering::AcqRel) + 1;
    let script_ctx = match script::current() {
        script::Context::Entry(k) => k,
        script::Context::Ambiguous(n) => format!("ambiguous({n})"),
        script::Context::Unknown => String::new(),
    };
    let mut s = STATE.0.lock().unwrap();
    if s.recovery == Recovery::AwaitPresent {
        s.recovery = Recovery::Ready
    }
    let DrawState {
        current,
        last,
        stable,
        ..
    } = &mut *s;
    if !current.is_empty() {
        stable.observe(frame, &last.elements, current);
    }
    let elements = if s.current.is_empty() {
        std::mem::take(&mut s.last.elements)
    } else {
        std::mem::take(&mut s.current)
    };
    s.last = Snapshot {
        frame,
        size: s.size,
        script: if dialogue_visible(&elements) {
            script_ctx.clone()
        } else {
            String::new()
        },
        last_script: script_ctx,
        elements,
        popups: s.popups.clone(),
    };
    let failed = std::mem::take(&mut s.mask_failed);
    if let Some((id, pixels)) = capture
        && let Some(req) = s.screenshot.as_mut()
        && req.id == id
    {
        req.frame = frame;
        req.result = Some(if failed {
            Err("mask_unavailable")
        } else {
            pixels.ok_or("readback_unavailable")
        });
    }
    s.mask_active = s
        .screenshot
        .as_ref()
        .is_some_and(|req| req.mask_art && req.result.is_none());
    STATE.1.notify_all();
}

pub fn start() {
    let Some(addr) = config::get().harness.clone() else {
        return;
    };
    if STARTED.set(()).is_err() {
        return;
    }
    // Native screenshots download the backbuffer on demand. Only HD needs
    // the separate transition staging surfaces.
    if crate::hd() {
        com::readback::ENABLED.store(true, Ordering::Relaxed);
    }
    let ready = config::get().harness_ready.clone();
    std::thread::spawn(move || serve(&addr, ready.as_deref()));
}

fn serve(addr: &str, ready: Option<&Path>) {
    let Ok(addr) = addr.parse::<std::net::SocketAddr>() else {
        return;
    };
    if !addr.ip().is_loopback() {
        return;
    }
    let listener = match TcpListener::bind(addr) {
        Ok(l) => l,
        Err(e) => {
            log(format_args!("harness_bind_failed\t{addr}\t{e}"));
            return;
        }
    };
    let bound = listener
        .local_addr()
        .map(|a| a.to_string())
        .unwrap_or_else(|_| addr.to_string());
    log(format_args!("harness_listening\t{bound}"));
    if let Some(path) = ready {
        let _ = fs::write(path, format!("{bound}\n"));
    }
    for stream in listener.incoming().flatten() {
        std::thread::spawn(move || handle_client(stream));
    }
}

fn handle_client(stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let Ok(writer) = stream.try_clone() else {
        return;
    };
    let mut writer = writer;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    while reader.read_line(&mut line).unwrap_or(0) > 0 {
        let resp = dispatch_line(line.trim());
        if writeln!(writer, "{resp}").is_err() || writer.flush().is_err() {
            break;
        }
        line.clear();
    }
}

fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn extract_str(line: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let idx = line.find(&needle)? + needle.len();
    let rest = line[idx..].trim_start().strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                'u' => {
                    let hex: String = (0..4).filter_map(|_| chars.next()).collect();
                    let code = u32::from_str_radix(&hex, 16).ok()?;
                    out.push(char::from_u32(code)?);
                }
                other => out.push(other),
            },
            other => out.push(other),
        }
    }
    None
}

fn extract_i64(line: &str, key: &str) -> Option<i64> {
    let needle = format!("\"{key}\"");
    let idx = line.find(&needle)? + needle.len();
    let rest = line[idx..].trim_start().strip_prefix(':')?.trim_start();
    let end = rest
        .find(|c: char| !c.is_ascii_digit() && c != '-')
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

fn extract_bool(line: &str, key: &str) -> Option<bool> {
    let needle = format!("\"{key}\"");
    let idx = line.find(&needle)? + needle.len();
    let rest = line[idx..].trim_start().strip_prefix(':')?.trim_start();
    if rest.starts_with("true") {
        Some(true)
    } else if rest.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

fn format_snapshot(snap: &Snapshot, text_only: bool, dialogue_meta: bool) -> String {
    let (cx, cy) = cursor();
    let mut out = format!(
        "{{\"ok\":true,\"frame\":{},\"size\":[{},{}],\"script\":{},\"last_script\":{},\"cursor\":[{cx},{cy}],\"elements\":[",
        snap.frame,
        snap.size[0],
        snap.size[1],
        json_str(&snap.script),
        json_str(&snap.last_script)
    );
    let mut first = true;
    for e in &snap.elements {
        if text_only && e.kind != "text" {
            continue;
        }
        if !first {
            out.push(',');
        }
        first = false;
        out.push_str(&format!(
            "{{\"kind\":{},\"role\":{},\"rect\":[{},{},{},{}],\"color\":\"0x{:08x}\"",
            json_str(&e.kind),
            json_str(&e.role),
            e.rect[0],
            e.rect[1],
            e.rect[2],
            e.rect[3],
            e.color
        ));
        if let Some(a) = &e.asset {
            out.push_str(&format!(",\"asset\":{}", json_str(a)));
        }
        if let Some(c) = e.crc {
            out.push_str(&format!(",\"crc\":\"{c:08x}\""));
        }
        if let Some([x, y, w, h]) = e.tile {
            out.push_str(&format!(",\"tile\":[{x},{y},{w},{h}]"));
        }
        if let Some(d) = &e.desc {
            out.push_str(&format!(",\"desc\":{}", json_str(d)));
        }
        if let Some(t) = &e.text {
            if dialogue_meta {
                out.push_str(&format!(",\"text_len\":{}", t.chars().count()));
            } else {
                out.push_str(&format!(",\"text\":{}", json_str(t)));
            }
        }
        if let Some(tag) = &e.tag {
            out.push_str(&format!(",\"tag\":{}", json_str(tag)));
        }
        out.push('}');
    }
    out.push_str("],\"popups\":[");
    for (i, p) in snap.popups.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "{{\"title\":{},\"text\":{},\"flags\":{},\"response\":{}}}",
            json_str(&p.title),
            json_str(&p.text),
            p.flags,
            p.response
        ));
    }
    out.push_str(&format!(
        "],\"diag\":{{\"present_calls\":{},\"hd_miss\":{},\"hd_gpu_binds\":{},\"hd_text_binds\":{},\"hd_text_fallbacks\":{},\"text_eligible\":{},\"hd_text_uploads\":{},\"text_skip_missing_glyph\":{},\"text_skip_unmatched_layout\":{},\"translation_hit_context\":{},\"translation_hit_ui\":{},\"translation_stale_source\":{},\"context_unresolved\":{}}}}}",
        crate::counters::present_calls.load(Ordering::Relaxed),
        crate::counters::hd_miss.load(Ordering::Relaxed),
        crate::counters::hd_gpu_binds.load(Ordering::Relaxed),
        crate::counters::hd_text_binds.load(Ordering::Relaxed),
        crate::counters::hd_text_fallbacks.load(Ordering::Relaxed),
        crate::counters::text_eligible.load(Ordering::Relaxed),
        crate::counters::hd_text_uploads.load(Ordering::Relaxed),
        crate::counters::text_skip_missing_glyph.load(Ordering::Relaxed),
        crate::counters::text_skip_unmatched_layout.load(Ordering::Relaxed),
        crate::counters::translation_hit_context.load(Ordering::Relaxed),
        crate::counters::translation_hit_ui.load(Ordering::Relaxed),
        crate::counters::translation_stale_source.load(Ordering::Relaxed),
        crate::counters::context_unresolved.load(Ordering::Relaxed),
    ));
    out
}

fn post_mouse(msg: u32, wp: WPARAM, x: i32, y: i32) {
    let h = hwnd();
    if h == 0 {
        return;
    }
    let lp = window::logical_to_lparam(x, y);
    unsafe {
        PostMessageW(h as HWND, msg, wp, lp);
    }
}

fn post_key(msg: u32, vk: u32, up: bool) {
    let h = hwnd();
    if h == 0 {
        return;
    }
    let lp: LPARAM = if up {
        (0xC000_0001u32) as i32 as isize
    } else {
        1
    };
    unsafe {
        PostMessageW(h as HWND, msg, vk as WPARAM, lp);
    }
}

pub(crate) fn dispatch_line(line: &str) -> String {
    let Some(cmd) = extract_str(line, "cmd") else {
        return "{\"ok\":false,\"error\":\"missing cmd\"}".to_owned();
    };
    match cmd.as_str() {
        "ping" | "status" => {
            let s = STATE.0.lock().unwrap();
            format!(
                "{{\"ok\":true,\"frame\":{},\"hwnd\":{},\"size\":[{},{}],\"headless\":{},\"device_lost\":{},\"movie_playing\":{},\"elapsed_ms\":{}}}",
                FRAME_COUNT.load(Ordering::Relaxed),
                hwnd(),
                s.size[0],
                s.size[1],
                headless(),
                s.recovery != Recovery::Ready,
                crate::window::movie_playing(),
                diagnostics::elapsed()
            )
        }
        "snapshot" => {
            let text_only = extract_bool(line, "text_only").unwrap_or(false);
            let dialogue_meta = extract_str(line, "dialogue_mode").as_deref() == Some("meta");
            let snap = STATE.0.lock().unwrap().last.clone();
            format_snapshot(&snap, text_only, dialogue_meta)
        }
        "hover" => {
            let (Some(x), Some(y)) = (extract_i64(line, "x"), extract_i64(line, "y")) else {
                return "{\"ok\":false,\"error\":\"missing x or y\"}".to_owned();
            };
            let (x, y) = (x as i32, y as i32);
            set_cursor(x, y);
            post_mouse(WM_MOUSEMOVE, 0, x, y);
            format!("{{\"ok\":true,\"cursor\":[{x},{y}]}}")
        }
        "click" => {
            let (Some(x), Some(y)) = (extract_i64(line, "x"), extract_i64(line, "y")) else {
                return "{\"ok\":false,\"error\":\"missing x or y\"}".to_owned();
            };
            let (x, y) = (x as i32, y as i32);
            let right = extract_str(line, "button").as_deref() == Some("right");
            let hold = extract_i64(line, "hold_ms").unwrap_or(60).clamp(10, 2000) as u64;
            let (vk, down, up, mk) = if right {
                (2usize, WM_RBUTTONDOWN, WM_RBUTTONUP, 0x0002usize)
            } else {
                (1usize, WM_LBUTTONDOWN, WM_LBUTTONUP, 0x0001usize)
            };
            set_cursor(x, y);
            post_mouse(WM_MOUSEMOVE, 0, x, y);
            std::thread::sleep(Duration::from_millis(16));
            KEY_DOWN[vk].store(true, Ordering::Release);
            com::input::enqueue(vk, true);
            KEY_EDGE[vk].store(true, Ordering::Release);
            post_mouse(down, mk, x, y);
            std::thread::sleep(Duration::from_millis(hold));
            KEY_DOWN[vk].store(false, Ordering::Release);
            com::input::enqueue(vk, false);
            post_mouse(up, 0, x, y);
            format!(
                "{{\"ok\":true,\"cursor\":[{x},{y}],\"frame\":{}}}",
                FRAME_COUNT.load(Ordering::Relaxed)
            )
        }
        "key" => {
            let Some(vk) = extract_i64(line, "vk").filter(|&v| (1..256).contains(&v)) else {
                return "{\"ok\":false,\"error\":\"invalid vk\"}".to_owned();
            };
            let hold = extract_i64(line, "hold_ms").unwrap_or(60).clamp(10, 2000) as u64;
            let idx = vk as usize;
            KEY_DOWN[idx].store(true, Ordering::Release);
            com::input::enqueue(idx, true);
            KEY_EDGE[idx].store(true, Ordering::Release);
            post_key(WM_KEYDOWN, vk as u32, false);
            std::thread::sleep(Duration::from_millis(hold));
            KEY_DOWN[idx].store(false, Ordering::Release);
            com::input::enqueue(idx, false);
            post_key(WM_KEYUP, vk as u32, true);
            format!(
                "{{\"ok\":true,\"vk\":{vk},\"frame\":{}}}",
                FRAME_COUNT.load(Ordering::Relaxed)
            )
        }
        "wait" => {
            let mode = extract_str(line, "mode").unwrap_or_else(|| "frames".to_owned());
            let count = extract_i64(line, "count").unwrap_or(1).max(1) as u64;
            let timeout = Duration::from_millis(
                extract_i64(line, "timeout_ms")
                    .unwrap_or(5000)
                    .clamp(50, 60000) as u64,
            );
            let text_only = extract_bool(line, "text_only").unwrap_or(false);
            let dialogue_meta = extract_str(line, "dialogue_mode").as_deref() == Some("meta");
            let deadline = Instant::now() + timeout;
            let mut guard = STATE.0.lock().unwrap();
            let stable_frames = extract_i64(line, "stable_frames").unwrap_or(10).max(1) as u64;
            let after_change = extract_bool(line, "after_change").unwrap_or(true);
            let base_frame = guard.last.frame;
            let baseline = matches!(mode.as_str(), "text" | "change").then(|| guard.last.clone());
            loop {
                let satisfied = match mode.as_str() {
                    "stable" => guard.stable.ready(
                        guard.last.frame,
                        base_frame,
                        stable_frames,
                        after_change,
                        text_only,
                    ),
                    "frames" => guard.last.frame.saturating_sub(base_frame) >= count,
                    "change" => {
                        let base = baseline.as_ref().unwrap();
                        guard.last.frame > base_frame
                            && (guard.last.script != base.script
                                || guard.last.elements != base.elements)
                    }
                    "text" => {
                        guard.last.frame > base_frame
                            && guard
                                .last
                                .elements
                                .iter()
                                .filter_map(|e| e.text.as_ref())
                                .ne(baseline
                                    .as_ref()
                                    .unwrap()
                                    .elements
                                    .iter()
                                    .filter_map(|e| e.text.as_ref()))
                    }
                    _ => true,
                };
                if satisfied {
                    break;
                }
                let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                    return r#"{"ok":false,"error":"timeout"}"#.to_owned();
                };
                let (g, _) = STATE.1.wait_timeout(guard, rem).unwrap();
                guard = g;
            }
            let snap = guard.last.clone();
            drop(guard);
            format_snapshot(&snap, text_only, dialogue_meta)
        }
        "screenshot" => {
            let Some(path) = extract_str(line, "path").filter(|s| !s.is_empty()) else {
                return "{\"ok\":false,\"error\":\"missing path\"}".to_owned();
            };
            if !Path::new(&path)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("png"))
            {
                return r#"{"ok":false,"error":"expected PNG path"}"#.to_owned();
            }
            let mask_art = extract_bool(line, "mask_art").unwrap_or(false);
            let timeout = Duration::from_millis(
                extract_i64(line, "timeout_ms")
                    .unwrap_or(5000)
                    .clamp(100, 30000) as u64,
            );
            let deadline = Instant::now() + timeout;
            let mut guard = STATE.0.lock().unwrap();
            if guard.recovery != Recovery::Ready {
                return r#"{"ok":false,"error":"device_lost"}"#.to_owned();
            }
            if guard.screenshot.is_some() {
                return r#"{"ok":false,"error":"screenshot busy"}"#.to_owned();
            }
            static NEXT: AtomicU64 = AtomicU64::new(1);
            guard.screenshot = Some(ScreenshotReq {
                id: NEXT.fetch_add(1, Ordering::Relaxed),
                mask_art,
                result: None,
                frame: 0,
            });
            loop {
                if guard
                    .screenshot
                    .as_ref()
                    .is_some_and(|r| r.result.is_some())
                {
                    break;
                }
                let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                    guard.mask_active = false;
                    guard.screenshot = None;
                    return "{\"ok\":false,\"error\":\"timeout\"}".to_owned();
                };
                let (g, _) = STATE.1.wait_timeout(guard, rem).unwrap();
                guard = g;
            }
            let req = guard.screenshot.take().unwrap();
            drop(guard);
            let result = req
                .result
                .unwrap()
                .map_err(str::to_owned)
                .and_then(|([w, h], bgra)| {
                    aoi_assets::hd::save_bgra(Path::new(&path), w, h, &bgra)
                        .map_err(|e| e.to_string())
                });
            if let Err(err) = result {
                format!("{{\"ok\":false,\"error\":{}}}", json_str(&err))
            } else {
                format!(
                    "{{\"ok\":true,\"path\":{},\"frame\":{},\"masked\":{}}}",
                    json_str(&path),
                    req.frame,
                    req.mask_art
                )
            }
        }
        "quit" => {
            let h = hwnd();
            if h != 0 {
                unsafe {
                    PostMessageW(h as HWND, WM_CLOSE, 0, 0);
                }
            }
            "{\"ok\":true}".to_owned()
        }
        _ => format!(
            "{{\"ok\":false,\"error\":{}}}",
            json_str(&format!("unknown cmd: {cmd}"))
        ),
    }
}

#[cfg(test)]
pub(crate) fn pending_capture() -> bool {
    STATE.0.lock().unwrap().screenshot.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fvf_and_decl_layouts() {
        let fvf = VertexLayout::from_fvf(0x0004 | 0x0040 | 0x0100);
        assert_eq!(fvf.pos_offset, Some(0));
        assert!(fvf.transformed);
        assert_eq!(fvf.color_offset, Some(16));
        assert_eq!(fvf.uv_offset, Some(20));

        let xyz = VertexLayout::from_fvf(0x0002 | 0x0040 | 0x0100);
        assert_eq!(xyz.pos_offset, Some(0));
        assert!(!xyz.transformed);
        assert_eq!(xyz.color_offset, Some(12));
        assert_eq!(xyz.uv_offset, Some(16));

        let elems = [
            D3DVERTEXELEMENT9 {
                Stream: 0,
                Offset: 0,
                Type: 2,
                Method: 0,
                Usage: 0,
                UsageIndex: 0,
            },
            D3DVERTEXELEMENT9 {
                Stream: 0,
                Offset: 12,
                Type: 4,
                Method: 0,
                Usage: 10,
                UsageIndex: 0,
            },
            D3DVERTEXELEMENT9 {
                Stream: 0,
                Offset: 16,
                Type: 1,
                Method: 0,
                Usage: 5,
                UsageIndex: 0,
            },
            D3DVERTEXELEMENT9 {
                Stream: 0xFF,
                Offset: 0,
                Type: 17,
                Method: 0,
                Usage: 0,
                UsageIndex: 0,
            },
        ];
        assert_eq!(VertexLayout::from_elements(&elems), xyz);
    }

    #[test]
    fn project_ortho_and_transformed_quads() {
        let mut s = DrawState {
            viewport: [0.0, 0.0, 1280.0, 720.0],
            proj: Matrix4x4 {
                M11: 2.0 / 1280.0,
                M22: -2.0 / 720.0,
                M41: -1.0,
                M42: 1.0,
                M44: 1.0,
                ..Default::default()
            },
            layout: VertexLayout::from_fvf(0x0002 | 0x0040 | 0x0100),
            ..Default::default()
        };
        let mut vb = Vec::new();
        for &(x, y, u, v) in &[
            (100.0f32, 200.0f32, 0.0f32, 0.0f32),
            (300.0, 200.0, 0.5, 0.0),
            (100.0, 260.0, 0.0, 0.25),
            (300.0, 260.0, 0.5, 0.25),
        ] {
            vb.extend_from_slice(&x.to_le_bytes());
            vb.extend_from_slice(&y.to_le_bytes());
            vb.extend_from_slice(&0.0f32.to_le_bytes());
            vb.extend_from_slice(&0x80FF_8040u32.to_le_bytes());
            vb.extend_from_slice(&u.to_le_bytes());
            vb.extend_from_slice(&v.to_le_bytes());
        }
        let (rect, uv, color) = project_vertices(&s, &vb, 24, 0, 4).unwrap();
        assert_eq!(rect, [100, 200, 200, 60]);
        assert_eq!(uv, Some([0.0, 0.0, 0.5, 0.25]));
        assert_eq!(color, 0x80FF_8040);

        // Transformed XYZRHW quad
        s.layout = VertexLayout::from_fvf(0x0004 | 0x0040 | 0x0100);
        let mut vb2 = Vec::new();
        for &(x, y) in &[(10.0f32, 20.0f32), (90.0, 70.0)] {
            vb2.extend_from_slice(&x.to_le_bytes());
            vb2.extend_from_slice(&y.to_le_bytes());
            vb2.extend_from_slice(&0.0f32.to_le_bytes());
            vb2.extend_from_slice(&1.0f32.to_le_bytes());
            vb2.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
            vb2.extend_from_slice(&0.0f32.to_le_bytes());
            vb2.extend_from_slice(&0.0f32.to_le_bytes());
        }
        let (rect2, _, color2) = project_vertices(&s, &vb2, 28, 0, 2).unwrap();
        assert_eq!(rect2, [10, 20, 80, 50]);
        assert_eq!(color2, 0xFFFF_FFFF);
    }

    #[test]
    fn split_stream_projection_and_tile() {
        let mut state = DrawState {
            layout: VertexLayout::from_elements(&[
                D3DVERTEXELEMENT9 {
                    Type: 3,
                    Usage: 9,
                    ..Default::default()
                },
                D3DVERTEXELEMENT9 {
                    Stream: 4,
                    Type: 2,
                    Usage: 5,
                    ..Default::default()
                },
            ]),
            texture_factor: 0x80402010,
            bound_tex: Some((
                TexMeta::Asset {
                    path: Some("ui/sample".into()),
                    crc: 0,
                    size: [512, 256],
                    tile: [256, 0, 512, 256],
                },
                256,
            )),
            ..Default::default()
        };
        let positions = [-0.505f32, 9.495, 0., 1., 127.5, 73.5, 0., 1.]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect::<Vec<_>>();
        state.streams[4] = Stream {
            vb: 1,
            offset: 4,
            stride: 12,
        };
        state.vb_shadows.insert(
            1,
            [9.0f32, 0., 0.25, 1., 0.5, 0.5, 1.]
                .into_iter()
                .flat_map(f32::to_le_bytes)
                .collect(),
        );
        let (rect, uv, color) = project_vertices(&state, &positions, 16, 0, 2).unwrap();
        assert_eq!(rect, [0, 10, 128, 64]);
        assert_eq!(color, 0x80402010);
        push_element(&mut state, rect, uv, color);
        assert_eq!(state.current[0].tile, Some([256, 64, 128, 64]));
    }

    fn example_text(value: &str) -> Element {
        Element {
            kind: "text".into(),
            role: "text".into(),
            text: Some(value.into()),
            tag: Some("[f9S30e0u]".into()),
            rect: [0, 0, 80, 20],
            color: u32::MAX,
            asset: None,
            desc: None,
            tile: None,
            crc: None,
        }
    }
    #[test]
    fn stable_wait_tracks_reveals_even_when_frames_are_skipped() {
        let mut stable = Stability::default();
        let mut previous = vec![example_text("old")];
        for (index, value) in ["old", "a", "a", "ab", "abc", "abc", "abc"]
            .into_iter()
            .enumerate()
        {
            let frame = index as u64 + 1;
            let next = vec![example_text(value)];
            stable.observe(frame, &previous, &next);
            assert_eq!(stable.ready(frame, 0, 3, true, true), frame == 7);
            previous = next;
        }
        assert!(!stable.ready(10, 7, 3, true, true));
        assert!(stable.ready(10, 7, 3, false, true));
        let mut image = example_text("");
        image.text = None;
        let mut next = previous.clone();
        next.push(image);
        stable.observe(11, &previous, &next);
        assert!(stable.ready(11, 7, 3, false, true));
        assert!(!stable.ready(11, 7, 3, false, false));
    }
    #[test]
    fn menu_text_does_not_activate_last_script() {
        let mut text = example_text("Example");
        assert!(dialogue_visible(std::slice::from_ref(&text)));
        text.tag = Some("[s4r30]".into());
        assert!(!dialogue_visible(&[text]));
        assert!(!dialogue_visible(&[]));
    }

    #[test]
    fn catalog_prefers_exact_then_nearest_padded_tile_at_same_origin() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("catalog.tsv");
        fs::write(
            &path,
            concat!(
                "ui/button.agf	ui	Sheet
",
                "ui/button.agf#0,0,224,87	ui	Normal
",
                "ui/button.agf#0,87,224,87	ui	Hover
",
                "ui/button.agf#0,87,225,87	ui	Exact
",
            ),
        )
        .unwrap();
        let cat = Catalog::load(&path);
        let lookup = |rect| cat.classify(Some("ui/button.agf"), 0, rect).1.unwrap();
        assert_eq!(lookup([0, 0, 221, 87]), "Normal");
        assert_eq!(lookup([0, 87, 221, 174]), "Hover");
        assert_eq!(lookup([0, 87, 225, 174]), "Exact");
        assert_eq!(lookup([0, 87, 220, 170]), "Hover");
        assert_eq!(lookup([0, 87, 219, 174]), "Sheet");
        assert_eq!(lookup([0, 87, 224, 169]), "Sheet");
        assert_eq!(lookup([1, 87, 225, 174]), "Sheet");
        assert_eq!(lookup([0, 86, 224, 173]), "Sheet");
    }

    #[test]
    fn catalog_lookup_and_roles() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("catalog.tsv");
        fs::write(
            &file,
            "key\trole\tdesc\nchipa/btn.agf#0,44,160,44\tui\t按钮「セーブ」(悬停)\nchipa/btn.agf\tui\t按钮图集\ndeadbeef\tui\t按CRC匹配\n",
        )
        .unwrap();
        let cat = Catalog::load(&file);
        assert_eq!(
            cat.classify(Some("chipa/btn.agf"), 0, [0, 44, 160, 88]),
            ("ui".to_owned(), Some("按钮「セーブ」(悬停)".to_owned()))
        );
        assert_eq!(
            cat.classify(Some("chipa/btn.agf"), 0, [0, 0, 160, 44]),
            ("ui".to_owned(), Some("按钮图集".to_owned()))
        );
        assert_eq!(
            cat.classify(None, 0xdeadbeef, [0, 0, 10, 10]),
            ("ui".to_owned(), Some("按CRC匹配".to_owned()))
        );
        assert_eq!(
            cat.classify(Some("ev/ev01.agf"), 0, [0, 0, 1280, 720]),
            ("event_cg".to_owned(), None)
        );
        assert!(is_art_role("event_cg"));
        assert!(is_art_role("portrait"));
        assert!(!is_art_role("ui"));
    }

    #[test]
    fn virtual_key_and_json_roundtrip() {
        KEY_DOWN[13].store(true, Ordering::Release);
        KEY_EDGE[13].store(true, Ordering::Release);
        assert_eq!(key_state(13, true) as u16, 0x8001);
        assert_eq!(key_state(13, true) as u16, 0x8000);
        KEY_DOWN[13].store(false, Ordering::Release);
        assert_eq!(key_state(13, true), 0);

        assert_eq!(
            extract_str(r#"{"cmd":"screenshot","path":"test\\a.png"}"#, "path").as_deref(),
            Some("test\\a.png")
        );
        assert_eq!(extract_i64(r#"{"x":-12,"y":340}"#, "x"), Some(-12));
        assert_eq!(extract_bool(r#"{"mask_art":true}"#, "mask_art"), Some(true));
        let ping = dispatch_line(r#"{"cmd":"ping"}"#);
        assert!(ping.contains("\"ok\":true"));
    }
}
