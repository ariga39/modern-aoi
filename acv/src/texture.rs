//! Separate managed textures retain the engine's dimensions and UV domain.
use super::*;
#[cfg(test)]
#[path = "gpu_fixture.rs"]
mod gpu_fixture;
use crate::{dialogue, hooks};
use std::{
    cell::Cell,
    collections::{HashMap, VecDeque},
};
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
struct Key {
    w: u32,
    h: u32,
    crc: u32,
}
impl Key {
    fn file(self) -> String {
        format!("{}x{}-{:08x}.png", self.w, self.h, self.crc)
    }
}
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
struct Region {
    frame: Option<u64>,
    text: Option<u64>,
    key: Key,
    rect: [u32; 4],
}
impl From<Key> for Region {
    fn from(key: Key) -> Self {
        Self {
            key,
            frame: None,
            text: None,
            rect: [0, 0, key.w, key.h],
        }
    }
}

// PGSVINTERFACE 0x20 carries the full cell and its clipped source RECT.
// Keep the descriptor local to the synchronous call, never in the COM object.
thread_local! {static CELL:Cell<Option<(u32,u32)>>=const{Cell::new(None)};}
pub(crate) fn dispatch(cell: u32, rect: u32, run: impl FnOnce() -> u32) -> u32 {
    let previous = CELL.replace(Some((cell, rect)));
    let result = run();
    CELL.set(previous);
    result
}
struct Pack {
    root: PathBuf,
    names: HashMap<String, Option<String>>,
    requests: Mutex<VecDeque<(String, Key)>>,
    paths: HashMap<String, Key>,
    by_key: HashMap<Key, String>,
    sizes: HashMap<(u32, u32), Vec<Key>>,
}
fn normalize(path: &str) -> String {
    path.replace('\\', "/")
        .trim_start_matches("./")
        .to_lowercase()
}
fn asset_path(source: Option<&str>, key: Option<Key>) -> Option<String> {
    let name = source.map(normalize);
    if let Some(pack) = pack() {
        if let Some(path) = name.as_deref().and_then(|p| pack.resolve(p))
            && key.is_none_or(|k| pack.paths[path] == k)
        {
            return Some(path.to_owned());
        }
        if let Some(path) = key.and_then(|k| pack.by_key.get(&k)) {
            return Some(path.clone());
        }
    }
    let name = name?;
    let Some((dir, leaf)) = name.rsplit_once('/') else {
        return Some(name);
    };
    let archive = dir.rsplit('/').next()?;
    let archive = match archive.strip_suffix(|c: char| c.is_ascii_lowercase()) {
        Some(prefix @ ("ev" | "kao" | "std")) => prefix,
        _ => archive,
    };
    Some(format!("{archive}/{leaf}"))
}

impl Pack {
    fn load(root: PathBuf) -> Option<Self> {
        let mut paths = HashMap::new();
        let mut by_key = HashMap::new();
        let mut sizes = HashMap::<_, Vec<Key>>::new();
        let t = std::fs::read_to_string(root.join("manifest.tsv")).ok()?;
        for row in t.lines().skip(1) {
            let v: Vec<_> = row.split('\t').collect();
            if v.len() != 15 {
                return None;
            }
            let k = Key {
                w: v[2].parse().ok()?,
                h: v[3].parse().ok()?,
                crc: u32::from_str_radix(v[11], 16).ok()?,
            };
            let norm = normalize(v[9]);
            if k.w == 0 || k.h == 0 || v[14] != k.file() || paths.insert(norm.clone(), k).is_some()
            {
                return None;
            }
            by_key.entry(k).or_insert(norm);
            sizes.entry((k.w, k.h)).or_default().push(k);
        }
        let mut names = HashMap::new();
        for path in paths.keys() {
            let name = path.rsplit('/').next()?;
            names
                .entry(name.to_owned())
                .and_modify(|v| *v = None)
                .or_insert(Some(path.clone()));
        }
        Some(Self {
            root,
            paths,
            by_key,
            sizes,
            names,
            requests: Mutex::default(),
        })
    }
    fn path(&self, name: &str) -> Option<Key> {
        let name = normalize(name);
        self.paths.get(self.resolve(&name)?).copied()
    }
    fn resolve<'a>(&'a self, name: &'a str) -> Option<&'a str> {
        if self.paths.contains_key(name) {
            return Some(name);
        }
        let leaf = name.rsplit('/').next()?;
        self.names.get(leaf)?.as_deref()
    }
}
// A VFS request can precede a deferred upload on another thread. Never
// assign the latest filename to a texture. Require a unique pixel match.
pub(crate) fn requested(name: &str) {
    let Some(pack) = pack() else { return };
    let name = normalize(name);
    let Some(path) = pack.resolve(&name) else {
        return;
    };
    let key = pack.paths[path];
    let mut q = pack.requests.lock().unwrap();
    q.retain(|(p, _)| p != path);
    q.push_front((path.to_owned(), key));
    q.truncate(128);
    tick!(agf_opened);
}
static PACK: OnceLock<Option<Pack>> = OnceLock::new();
fn pack() -> Option<&'static Pack> {
    PACK.get_or_init(|| {
        if !hd() && !crate::harness::enabled() {
            return None;
        }
        let pack = Pack::load(config::get().hd_dir.clone()?)?;
        log(format_args!(
            "manifest\tassets={}\tmetadata_only={}",
            pack.paths.len(),
            !hd()
        ));
        Some(pack)
    })
    .as_ref()
}
thread_local! {static SIZE:Cell<Option<(u32,u32)>>=const{Cell::new(None)};}
pub(crate) fn scope(w: u32, h: u32, call: impl FnOnce() -> u32) -> u32 {
    let prev = SIZE.replace(Some((w, h)));
    let result = call();
    SIZE.set(prev);
    result
}

pub(super) struct Upload {
    side: u32,
    source: Option<String>,
    size: Option<(u32, u32)>,
    locked: Option<D3DLOCKED_RECT>,
    written: bool,
    key: Option<Region>,
    rgba: Option<std::sync::Arc<Vec<u8>>>,
    detail: Option<String>,
    meta: Option<crate::harness::TexMeta>,
}
impl Upload {
    fn skip(&self, reason: &str) {
        tick!(hd_text_fallbacks);
        if let Some(detail) = &self.detail {
            log(format_args!("text_skip\t{reason}\t{detail}"))
        }
    }
    fn miss(&self) {
        tick!(hd_miss);
        if LOG.get().is_none() {
            return;
        }
        let mut size = self.size.unwrap_or((self.side, self.side));
        let mut rect = None;
        let mut crc = None;
        if let Some(region) = self.key {
            size = (region.key.w, region.key.h);
            rect = Some(region.rect);
            crc = Some(region.key.crc);
        } else if let Some((cell, r)) = CELL.get()
            && let Some([w, h, _, ptr]) = hooks::read::<4>(cell)
        {
            size = (w, h);
            rect = hooks::read::<4>(r);
            if let Some(n) = w
                .checked_mul(h)
                .and_then(|v| v.checked_mul(4))
                .filter(|n| (1..=64 << 20).contains(n))
            {
                let mut data = vec![0u8; n as usize];
                if hooks::copy(ptr, data.as_mut_ptr().cast(), data.len()) {
                    crc = Some(crc32fast::hash(&data))
                }
            }
        }
        diagnostics::texture(self.source.as_deref(), size, crc, self.side, rect);
    }
    unsafe fn pixels(&self, l: D3DLOCKED_RECT, cell: [u32; 4], rect: [u32; 4]) -> Option<Vec<u8>> {
        let [w, h, _, ptr] = cell;
        let [x, y, right, bottom] = rect;
        let (width, height) = (right.checked_sub(x)?, bottom.checked_sub(y)?);
        if width == 0
            || height == 0
            || right > w
            || bottom > h
            || width.max(height).checked_next_power_of_two() != Some(self.side)
            || l.Pitch <= 0
            || width.checked_mul(4)? > l.Pitch as u32
            || l.pBits.is_null()
        {
            return None;
        }
        let len = w.checked_mul(h)?.checked_mul(4)? as usize;
        if len > 64 << 20 {
            return None;
        }
        let mut pixels = vec![0u8; len];
        if !hooks::copy(ptr, pixels.as_mut_ptr().cast(), len) {
            return None;
        }
        for i in 0..height {
            let start = (((y + i) * w + x) * 4) as usize;
            let row = &pixels[start..start + width as usize * 4];
            let addr =
                (l.pBits as usize).checked_add((i as usize).checked_mul(l.Pitch as usize)?)?;
            // The active D3D lock covers this origin-aligned rectangle.
            if unsafe { std::slice::from_raw_parts(addr as *const u8, row.len()) } != row {
                return None;
            }
        }
        Some(pixels)
    }
    unsafe fn dialogue(
        &mut self,
        l: D3DLOCKED_RECT,
        limit: [u32; 2],
    ) -> Result<Region, &'static str> {
        let (cell, r) = CELL.get().ok_or("no_cell")?;
        let desc = hooks::read::<4>(cell).ok_or("cell_descriptor")?;
        let [w, h, _, _] = desc;
        self.size = Some((w, h));
        if w > 4096 || w > limit[0] / 2 || h > limit[1] / 2 || w.saturating_mul(h) > 4 << 20 {
            return Err("cell_extent");
        }
        let rect = hooks::read::<4>(r).ok_or("source_rect")?;
        let src = unsafe { self.pixels(l, desc, rect) }.ok_or("rectangle_or_pixels")?;
        let rgba = dialogue::raster_cell(&src, desc, rect)?;
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        self.rgba = Some(rgba);
        Ok(Region {
            key: Key { w, h, crc: 0 },
            rect,
            frame: None,
            text: Some(NEXT.fetch_add(1, Ordering::Relaxed)),
        })
    }

    unsafe fn tile(
        &self,
        pack: &Pack,
        l: D3DLOCKED_RECT,
        cell: [u32; 4],
        rect: [u32; 4],
    ) -> Option<Region> {
        let [w, h, _, _] = cell;
        let candidates = pack.sizes.get(&(w, h))?;
        let pixels = unsafe { self.pixels(l, cell, rect) }?;
        let key = Key {
            w,
            h,
            crc: crc32fast::hash(&pixels),
        };
        if !candidates.contains(&key) {
            return None;
        }
        if let Some(path) = self.source.as_deref().and_then(|s| pack.path(s)) {
            if path != key {
                return None;
            }
            tick!(hd_hit_by_path);
        } else if pack
            .requests
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, k)| *k == key)
            .count()
            == 1
        {
            tick!(hd_hit_by_path);
        } else {
            tick!(hd_hit_by_crc);
        }
        if tick!(hd_tile_hits) <= 64 {
            log(format_args!("hd_tile\t{}\t{rect:?}", key.file()))
        }
        Some(Region {
            key,
            rect,
            frame: None,
            text: None,
        })
    }
    unsafe fn region(&self, pack: &Pack, l: D3DLOCKED_RECT) -> Option<Region> {
        if let Some((cell, rect)) = CELL.get() {
            let descriptor = hooks::read::<4>(cell)?;
            let r = hooks::read::<4>(rect)?;
            if r != [0, 0, descriptor[0], descriptor[1]] {
                let result = unsafe { self.tile(pack, l, descriptor, r) };
                if result.is_none() {
                    tick!(hd_tile_misses);
                }
                return result;
            }
        }
        unsafe { self.identify(pack, l) }.map(Into::into)
    }
    unsafe fn identify(&self, pack: &Pack, l: D3DLOCKED_RECT) -> Option<Key> {
        unsafe {
            if l.pBits.is_null() || l.Pitch <= 0 {
                return None;
            }
            let mut hashes = HashMap::new();
            let mut compute = |w: u32, h: u32| {
                if w > self.side
                    || h > self.side
                    || w * 4 > l.Pitch as u32
                    || !pack.sizes.contains_key(&(w, h))
                {
                    return None;
                }
                Some(*hashes.entry((w, h)).or_insert_with(|| {
                    let mut hash = crc32fast::Hasher::new();
                    for y in 0..h {
                        hash.update(std::slice::from_raw_parts(
                            (l.pBits as *const u8).add(y as usize * l.Pitch as usize),
                            w as usize * 4,
                        ));
                    }
                    Key {
                        w,
                        h,
                        crc: hash.finalize(),
                    }
                }))
            };
            let mut found = None;
            if let Some(name) = self.source.as_deref().map(normalize)
                && let Some(k) = pack.path(&name)
            {
                if self.size.is_some_and(|d| d != (k.w, k.h)) || compute(k.w, k.h) != Some(k) {
                    return None;
                }
                found = Some((pack.resolve(&name)?.to_owned(), k));
            } else {
                let candidates = pack.requests.lock().unwrap().clone();
                for (path, k) in candidates {
                    if k.w.max(k.h).checked_next_power_of_two() != Some(self.side)
                        || self
                            .size
                            .is_some_and(|s| s != (k.w, k.h) && s != (self.side, self.side))
                        || compute(k.w, k.h) != Some(k)
                    {
                        continue;
                    }
                    if found.is_some() {
                        return None;
                    }
                    found = Some((path, k))
                }
            }
            if let Some((path, key)) = found {
                if tick!(hd_hit_by_path) <= 32 {
                    log(format_args!("hd_path\t{}\t{}", path, key.file()))
                }
                return Some(key);
            }
            let (w, h) = self.size?;
            let key = compute(w, h)?;
            if pack.sizes[&(w, h)].contains(&key) {
                tick!(hd_hit_by_crc);
                Some(key)
            } else {
                None
            }
        }
    }
}
static TABLE: OnceLock<Slots> = OnceLock::new();
pub(super) unsafe fn query_image(obj: Object, iid: GUID, out: *mut Object) -> i32 {
    unsafe {
        let hr = diagnostics::hr(
            "QueryInterface",
            native::<IUnknown>(obj).query(&iid, out.cast()).0,
        );
        if hr >= 0 && *out == inner(obj) {
            drop(IUnknown::from_raw((*out).cast()));
            add(obj);
            *out = obj
        }
        hr
    }
}
pub(super) unsafe extern "system" fn create_texture(
    obj: Object,
    w: u32,
    h: u32,
    levels: u32,
    usage: u32,
    fmt: u32,
    pool: u32,
    out: *mut Object,
    shared: u32,
) -> i32 {
    unsafe {
        let fmt = D3DFORMAT(fmt);
        let pool = D3DPOOL(pool as _);
        let hr = invoke!(
            obj,
            IDirect3DDevice9,
            CreateTexture,
            w,
            h,
            levels,
            usage,
            fmt,
            pool,
            out.cast(),
            shared as _
        );
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        if n < 8 || n.is_power_of_two() || hr != 0 {
            log(format_args!(
                "CreateTexture\t{n}\t{:x?}\t{hr:x}",
                [
                    w,
                    h,
                    levels,
                    usage,
                    fmt.0,
                    pool.0 as u32,
                    out as u32,
                    shared
                ]
            ))
        }
        if hr >= 0
            && !out.is_null()
            && !(*out).is_null()
            && w == h
            && w.is_power_of_two()
            && (levels, usage, fmt, pool, shared) == (1, 0, D3DFMT_A8R8G8B8, D3DPOOL_MANAGED, 0)
            && (crate::harness::enabled()
                || (state(obj).is_some_and(|s| s.limit.iter().all(|x| w <= x / 2))
                    && (pack().is_some()
                        || dialogue::active()
                        || readback::ENABLED.load(Ordering::Relaxed) && CELL.get().is_some())))
        {
            let table = TABLE.get_or_init(|| {
                let mut t = forwarding_table();
                t[index!(IDirect3DResource9_Vtbl, GetDevice)] = get_parent as *const () as usize;
                t[index!(IDirect3DTexture9_Vtbl, GetSurfaceLevel)] = surface as *const () as usize;
                t[index!(IDirect3DTexture9_Vtbl, LockRect)] = lock as *const () as usize;
                t[index!(IDirect3DTexture9_Vtbl, UnlockRect)] = unlock as *const () as usize;
                t
            });
            let upload = Upload {
                side: w,
                source: hooks::source(),
                size: SIZE.get(),
                locked: None,
                written: false,
                key: None,
                rgba: None,
                detail: None,
                meta: None,
            };
            *out = wrap(*out, obj, table, Some(upload));
        }
        hr
    }
}
unsafe extern "system" fn lock(
    obj: Object,
    level: u32,
    p: *mut D3DLOCKED_RECT,
    r: *const RECT,
    flags: u32,
) -> i32 {
    unsafe {
        let hr = diagnostics::hr(
            "Texture.LockRect",
            invoke!(obj, IDirect3DTexture9, LockRect, level, p, r.cast(), flags),
        );
        track_lock(obj, level, p, r, flags, hr)
    }
}
unsafe fn track_lock(
    obj: Object,
    level: u32,
    p: *mut D3DLOCKED_RECT,
    r: *const RECT,
    flags: u32,
    hr: i32,
) -> i32 {
    unsafe {
        if hr >= 0 && flags & D3DLOCK_READONLY as u32 == 0 {
            let mut u = (*obj.cast::<Adapter>())
                .image
                .as_ref()
                .unwrap()
                .lock()
                .unwrap();
            u.key = None;
            u.meta = None;
            u.rgba = None;
            u.detail = None;
            if !u.written {
                if let Some(name) = hooks::source() {
                    u.source = Some(name)
                }
                if let Some(dims) = SIZE.get() {
                    u.size = Some(dims)
                }
            }
            if !u.written
                && !p.is_null()
                && level == 0
                && (r.is_null() || ((*r).left == 0 && (*r).top == 0))
            {
                if !r.is_null() {
                    let dims = ((*r).right as u32, (*r).bottom as u32);
                    let required = if let Some((_, rect)) = CELL.get() {
                        hooks::read::<4>(rect)
                            .map(|[x, y, r, b]| (r.wrapping_sub(x), b.wrapping_sub(y)))
                    } else {
                        u.size
                    };
                    if required.is_some_and(|(w, h)| w > dims.0 || h > dims.1) {
                        u.written = true;
                        return hr;
                    }
                    u.size.get_or_insert(dims);
                }
                u.locked = Some(*p);
            }
            u.written = true;
        }
        hr
    }
}
unsafe extern "system" fn unlock(obj: Object, level: u32) -> i32 {
    unsafe { finish(obj, || invoke!(obj, IDirect3DTexture9, UnlockRect, level)) }
}
unsafe fn finish(obj: Object, run: impl FnOnce() -> i32) -> i32 {
    unsafe {
        let mut u = (*obj.cast::<Adapter>())
            .image
            .as_ref()
            .unwrap()
            .lock()
            .unwrap();
        if let Some(l) = u.locked.take() {
            if dialogue::active()
                && let Some(scene) = state((*obj.cast::<Adapter>()).parent)
            {
                let result = u.dialogue(l, scene.limit);
                if !matches!(result, Err("empty_piece" | "decoration")) {
                    tick!(text_eligible);
                }
                match result {
                    Err("missing_glyph") => {
                        tick!(text_skip_missing_glyph);
                    }
                    Err("unmatched_layout" | "missing_identity") => {
                        tick!(text_skip_unmatched_layout);
                    }
                    _ => {}
                }
                if LOG.get().is_some() {
                    u.detail = Some(dialogue::detail(u.size, u.side))
                }
                match result {
                    Ok(key) => u.key = Some(key),
                    Err("empty_piece" | "decoration") => {}
                    Err(reason) => u.skip(reason),
                }
            } else if readback::ENABLED.load(Ordering::Relaxed)
                && let Some(frame) = transition(obj, &u, l)
            {
                u.key = Some(frame);
            } else if !dialogue::active()
                && let Some(pack) = pack()
            {
                u.key = u.region(pack, l);
                if u.key.is_none() {
                    u.miss()
                }
            }
            if crate::harness::enabled() {
                u.meta = Some(if let Some(ts) = crate::harness::current_text() {
                    crate::harness::TexMeta::Text {
                        text: ts.text,
                        tag: ts.tag,
                    }
                } else if let Some(region) = u.key {
                    let path = asset_path(u.source.as_deref(), Some(region.key));
                    crate::harness::TexMeta::Asset {
                        path,
                        crc: region.key.crc,
                        size: [region.key.w, region.key.h],
                        tile: region.rect,
                    }
                } else if let Some(src) = &u.source {
                    let (w, h) = u.size.unwrap_or((u.side, u.side));
                    let rect = CELL
                        .get()
                        .and_then(|(_, r)| hooks::read::<4>(r))
                        .unwrap_or([0, 0, w, h]);
                    crate::harness::TexMeta::Asset {
                        path: asset_path(Some(src), None),
                        crc: 0,
                        size: [w, h],
                        tile: rect,
                    }
                } else {
                    let (w, h) = u.size.unwrap_or((u.side, u.side));
                    crate::harness::TexMeta::Unknown {
                        size: [w, h],
                        side: u.side,
                    }
                });
                if !hd() {
                    // Keep the manifest identity, never a renderable HD request.
                    u.key = None;
                }
            }
        }
        let hr = diagnostics::hr("UnlockRect", run());
        if hr < 0 {
            if u.rgba.is_some() {
                u.skip("native_unlock")
            }
            u.key = None
        }
        hr
    }
}
// A level-zero surface owns one texture adapter reference. Both lock
// interfaces invalidate the same upload on any later writable mapping.
unsafe extern "system" fn surface(obj: Object, level: u32, out: *mut Object) -> i32 {
    unsafe {
        let hr = diagnostics::hr(
            "GetSurfaceLevel",
            invoke!(obj, IDirect3DTexture9, GetSurfaceLevel, level, out.cast()),
        );
        if hr >= 0 && level == 0 && !out.is_null() && !(*out).is_null() {
            static SURFACE: OnceLock<Slots> = OnceLock::new();
            let table = SURFACE.get_or_init(|| {
                let mut t = forwarding_table();
                t[index!(IUnknown_Vtbl, QueryInterface)] = query_surface as *const () as usize;
                t[index!(IDirect3DSurface9_Vtbl, LockRect)] = map_surface as *const () as usize;
                t[index!(IDirect3DSurface9_Vtbl, UnlockRect)] = unmap_surface as *const () as usize;
                t
            });
            tick!(surface_levels);
            *out = wrap(*out, obj, table, None);
        }
        hr
    }
}
unsafe extern "system" fn query_surface(obj: Object, id: *const GUID, out: *mut Object) -> i32 {
    unsafe {
        if id.is_null() || out.is_null() {
            return E_POINTER.0;
        }
        query_image(obj, id.read_unaligned(), out)
    }
}
unsafe extern "system" fn map_surface(
    obj: Object,
    p: *mut D3DLOCKED_RECT,
    r: *const RECT,
    flags: u32,
) -> i32 {
    unsafe {
        let hr = diagnostics::hr(
            "Surface.LockRect",
            invoke!(obj, IDirect3DSurface9, LockRect, p, r.cast(), flags),
        );
        tick!(surface_locks);
        track_lock((*obj.cast::<Adapter>()).parent, 0, p, r, flags, hr)
    }
}
unsafe extern "system" fn unmap_surface(obj: Object) -> i32 {
    unsafe {
        finish((*obj.cast::<Adapter>()).parent, || {
            invoke!(obj, IDirect3DSurface9, UnlockRect)
        })
    }
}
// Snapshot tiles live exactly as long as their CPU frame. They never
// compete with art and glyph textures in the managed LRU.
struct Frame {
    tiles: Vec<((Region, u32), IDirect3DTexture9)>,
    key: Key,
    id: u64,
    rgba: Vec<u8>,
}

pub(super) unsafe fn remember(obj: Object, [w, h]: [u32; 2], low: &[u8], mut high: Vec<u8>) {
    let key = Key {
        w,
        h,
        crc: crc32fast::hash(low),
    };
    for p in high.as_chunks_mut::<4>().0 {
        p.swap(0, 2)
    }
    let mut cache = unsafe { (*obj.cast::<Adapter>()).cache.lock().unwrap() };
    cache.serial += 1;
    let id = cache.serial;
    cache.frames.truncate(1);
    cache.frames.push_front(Frame {
        tiles: Vec::new(),
        key,
        id,
        rgba: high,
    });
}

unsafe fn transition(obj: Object, u: &Upload, l: D3DLOCKED_RECT) -> Option<Region> {
    let (cell, r) = CELL.get()?;
    let desc = hooks::read::<4>(cell)?;
    let [w, h, _, _] = desc;
    let device = unsafe { (*obj.cast::<Adapter>()).parent.cast::<Adapter>() };
    let cache = unsafe { (*device).cache.lock().unwrap() };
    if !cache.frames.iter().any(|f| (f.key.w, f.key.h) == (w, h)) {
        return None;
    }
    let rect = hooks::read::<4>(r)?;
    let bytes = unsafe { u.pixels(l, desc, rect) }?;
    let key = Key {
        w,
        h,
        crc: crc32fast::hash(&bytes),
    };
    let frame = cache.frames.iter().find(|f| f.key == key)?;
    log(format_args!("transition_tile\t{:08x}\t{rect:?}", key.crc));
    Some(Region {
        key,
        rect,
        frame: Some(frame.id),
        text: None,
    })
}

pub(super) struct Cache {
    frames: VecDeque<Frame>,
    serial: u64,
    limit: usize,
    used: usize,
    entries: lru::LruCache<(Region, u32), IDirect3DTexture9>,
    mask: Option<IDirect3DTexture9>,
}
impl Default for Cache {
    fn default() -> Self {
        Self {
            frames: VecDeque::new(),
            serial: 0,
            limit: 256 << 20,
            used: 0,
            // Capacity is measured in bytes, not entry count.
            entries: lru::LruCache::unbounded(),
            mask: None,
        }
    }
}
impl Cache {
    pub(super) fn clear_frames(&mut self) {
        self.frames.clear();
    }
    unsafe fn neutral_mask(&mut self, obj: Object) -> Option<*mut c_void> {
        if let Some(t) = &self.mask {
            return Some(t.as_raw());
        }
        unsafe {
            let mut raw = std::ptr::null_mut();
            if invoke!(
                obj,
                IDirect3DDevice9,
                CreateTexture,
                1,
                1,
                1,
                0,
                D3DFMT_A8R8G8B8,
                D3DPOOL_MANAGED,
                &mut raw,
                std::ptr::null_mut()
            ) < 0
                || raw.is_null()
            {
                return None;
            }
            let gpu = IDirect3DTexture9::from_raw(raw);
            let mut l = D3DLOCKED_RECT::default();
            if (gpu.vtable().LockRect)(raw, 0, &mut l, std::ptr::null(), 0).is_err() {
                return None;
            }
            if !l.pBits.is_null() {
                std::ptr::copy_nonoverlapping(
                    [0x78u8, 0x78, 0x78, 0xFF].as_ptr(),
                    l.pBits.cast(),
                    4,
                );
            }
            if (gpu.vtable().UnlockRect)(raw, 0).is_err() || l.pBits.is_null() {
                return None;
            }
            let ptr = gpu.as_raw();
            self.mask = Some(gpu);
            Some(ptr)
        }
    }
    fn find(&mut self, id: (Region, u32)) -> Option<*mut c_void> {
        self.entries.get(&id).map(|gpu| gpu.as_raw())
    }
    fn reserve(&mut self, side: u32) -> bool {
        let bytes = side as u64 * side as u64 * 16;
        if bytes > self.limit as u64 {
            return false;
        }
        while self.used + bytes as usize > self.limit {
            let ((_, old), _) = self.entries.pop_lru().unwrap();
            self.used -= old as usize * old as usize * 16;
            tick!(hd_lru_evictions);
        }
        true
    }
    fn push(&mut self, id: (Region, u32), t: IDirect3DTexture9) {
        self.used += id.1 as usize * id.1 as usize * 16;
        self.entries.put(id, t);
    }
    unsafe fn resolve(
        &mut self,
        obj: Object,
        region: Region,
        side: u32,
        text: Option<&[u8]>,
    ) -> Result<*mut c_void, &'static str> {
        unsafe {
            let key = region.key;
            let id = (region, side);
            let slot = if let Some(frame) = region.frame {
                let slot = self
                    .frames
                    .iter_mut()
                    .find(|f| f.id == frame && f.key == key)
                    .ok_or("expired_frame")?;
                if let Some((_, gpu)) = slot.tiles.iter().find(|(k, _)| *k == id) {
                    return Ok(gpu.as_raw());
                }
                let used: u64 = slot
                    .tiles
                    .iter()
                    .map(|((_, s), _)| u64::from(*s).pow(2) * 16)
                    .sum();
                if used + u64::from(side).pow(2) * 16 > 128 << 20 {
                    return Err("snapshot_limit");
                }
                Some(slot)
            } else {
                if let Some(t) = self.find(id) {
                    return Ok(t);
                }
                if !self.reserve(side) {
                    return Err("cache_limit");
                }
                None
            };
            let img;
            let pixels = if let Some(f) = &slot {
                &f.rgba[..]
            } else if let Some(rgba) = text {
                rgba
            } else {
                let path = pack().ok_or("missing_pack")?.root.join(key.file());
                img = aoi_assets::hd::load_png(&path, key.w as usize * 2, key.h as usize * 2)
                    .map_err(|_| "invalid_png")?;
                img.as_raw()
            };
            let mut tex = std::ptr::null_mut();
            if diagnostics::hr(
                "HD.CreateTexture",
                invoke!(
                    obj,
                    IDirect3DDevice9,
                    CreateTexture,
                    side * 2,
                    side * 2,
                    1,
                    0,
                    D3DFMT_A8R8G8B8,
                    D3DPOOL_MANAGED,
                    &mut tex,
                    std::ptr::null_mut()
                ),
            ) < 0
                || tex.is_null()
            {
                return Err("gpu_create");
            }
            let gpu = IDirect3DTexture9::from_raw(tex);
            let mut l = D3DLOCKED_RECT::default();
            if diagnostics::hr(
                "HD.LockRect",
                (gpu.vtable().LockRect)(tex, 0, &mut l, std::ptr::null(), 0).0,
            ) < 0
            {
                return Err("gpu_lock");
            }
            let ok = write(l, side * 2, pixels, key.w * 2, region.rect);
            if diagnostics::hr("HD.UnlockRect", (gpu.vtable().UnlockRect)(tex, 0).0) < 0 {
                return Err("gpu_unlock");
            }
            if !ok {
                return Err("gpu_pitch");
            }
            if let Some(frame) = slot {
                frame.tiles.push((id, gpu));
            } else {
                self.push(id, gpu)
            }
            if text.is_some() {
                tick!(hd_text_uploads);
            } else {
                tick!(hd_gpu_uploads);
            }
            Ok(tex)
        }
    }
}
unsafe fn write(l: D3DLOCKED_RECT, side: u32, rgba: &[u8], w: u32, rect: [u32; 4]) -> bool {
    unsafe {
        if l.Pitch < (side * 4) as i32 || l.pBits.is_null() {
            return false;
        }
        for y in 0..side as usize {
            let row = std::slice::from_raw_parts_mut(
                (l.pBits as *mut u8).add(y * l.Pitch as usize),
                side as usize * 4,
            );
            row.fill(0);
            let [x, top, right, bottom] = rect;
            if y < ((bottom - top) * 2) as usize {
                let start = ((y + top as usize * 2) * w as usize + x as usize * 2) * 4;
                let src = &rgba[start..start + (right - x) as usize * 8];
                for (out, p) in row
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(src.as_chunks::<4>().0)
                {
                    out.copy_from_slice(&[p[2], p[1], p[0], p[3]])
                }
            }
        }
        true
    }
}
pub(super) unsafe fn masked_draw(obj: Object, draw: impl FnOnce() -> i32) -> i32 {
    unsafe {
        let mask = (*obj.cast::<Adapter>())
            .cache
            .lock()
            .unwrap()
            .neutral_mask(obj);
        let device = native::<IDirect3DDevice9>(obj);
        if let Some(mask) = mask
            && let Ok(original) = device.GetTexture(0)
            && invoke!(obj, IDirect3DDevice9, SetTexture, 0, mask) >= 0
        {
            let hr = draw();
            if invoke!(obj, IDirect3DDevice9, SetTexture, 0, original.as_raw()) < 0 || hr < 0 {
                crate::harness::mask_failed();
            }
            return hr;
        }
        crate::harness::mask_failed();
        draw()
    }
}
pub(super) unsafe extern "system" fn bind(obj: Object, stage: u32, t: Object) -> i32 {
    unsafe {
        let call = |t| invoke!(obj, IDirect3DDevice9, SetTexture, stage, t);
        let bound = |hr: i32, snapshot: bool| {
            if stage == 0 && hr >= 0 {
                (*obj.cast::<Adapter>())
                    .transition
                    .store(snapshot, Ordering::Relaxed);
            }
            hr
        };
        if !t.is_null() && TABLE.get().is_some_and(|vt| vt.as_ptr() == *t) {
            let u = (*t.cast::<Adapter>())
                .image
                .as_ref()
                .unwrap()
                .lock()
                .unwrap();
            if crate::harness::enabled() && stage == 0 {
                crate::harness::set_texture(stage, u.meta.clone().map(|m| (m, u.side)));
            }
            if let Some(key) = u.key
                && state(obj).is_some()
            {
                let mut cache = (*obj.cast::<Adapter>()).cache.lock().unwrap();
                let reason =
                    match cache.resolve(obj, key, u.side, u.rgba.as_ref().map(|v| v.as_slice())) {
                        Err(reason) => reason,
                        Ok(hd) => {
                            let hr = diagnostics::hr("HD.SetTexture", call(hd));
                            if hr >= 0 {
                                if u.rgba.is_some() {
                                    tick!(hd_text_binds);
                                } else {
                                    tick!(hd_gpu_binds);
                                }
                                return bound(hr, key.frame.is_some());
                            }
                            "gpu_bind"
                        }
                    };
                if u.rgba.is_some() {
                    u.skip(reason)
                } else {
                    u.miss()
                }
            }
            return bound(diagnostics::hr("SetTexture", call(inner(t).cast())), false);
        }
        if crate::harness::enabled() && stage == 0 {
            crate::harness::set_texture(stage, None);
        }
        bound(diagnostics::hr("SetTexture", call(t.cast())), false)
    }
}
#[test]
fn lru_and_uv() {
    let before = gpu_fixture::FREED.get();
    let mut c = Cache {
        limit: 2 * 16 * 64,
        ..Default::default()
    };
    let id = |crc| (Key { w: 5, h: 3, crc }.into(), 8);
    for i in 1..=2 {
        assert!(c.reserve(8));
        c.push(id(i), gpu_fixture::empty_texture())
    }
    assert!(c.find(id(1)).is_some());
    assert!(c.reserve(8));
    assert!(c.find(id(2)).is_none());
    assert_eq!(c.used, 8 * 8 * 16);
    assert!(!c.reserve(32));
    assert_eq!(c.entries.peek_lru().unwrap().0, &id(1));
    c.push(id(3), gpu_fixture::empty_texture());
    assert_eq!(c.used, c.limit);
    assert_eq!(c.entries.len(), 2);
    assert!(c.reserve(4));
    assert_eq!(c.entries.peek_lru().unwrap().0, &id(3));
    assert_eq!(c.used, 8 * 8 * 16);
    assert_eq!(gpu_fixture::FREED.get() - before, 2);
    drop(c);
    assert_eq!(gpu_fixture::FREED.get() - before, 3);
    let mut bytes = [255u8; 16 * 68];
    let l = D3DLOCKED_RECT {
        Pitch: 68,
        pBits: bytes.as_mut_ptr().cast(),
    };
    assert!(unsafe { write(l, 16, &[1, 2, 3, 4].repeat(60), 10, [0, 0, 5, 3]) });
    assert_eq!(&bytes[5 * 68 + 36..5 * 68 + 44], &[3, 2, 1, 4, 0, 0, 0, 0]);
    assert_eq!(bytes[6 * 68], 0);
    for d in [5., 3.] {
        assert_eq!(d / 8., (2. * d) / 16.)
    }
}
