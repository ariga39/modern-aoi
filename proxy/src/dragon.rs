//! Observe each verified scenario producer through its public imports.
//! Never hold the tracker across an engine call.
use crate::{diag, input::LAYOUT};
use aoi_assets::profile::{Adm, Sites};
enum ReadPart {
    Header,
    Records,
    Payload,
}

use std::{
    collections::HashMap,
    ffi::CStr,
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
type Word = usize;
static BASE: AtomicUsize = AtomicUsize::new(0);
static AGS: AtomicUsize = AtomicUsize::new(0);
static STATE: LazyLock<Mutex<Tracker>> = LazyLock::new(Default::default);
fn with<T>(f: impl FnOnce(&mut Tracker) -> T) -> T {
    f(&mut STATE.lock().unwrap_or_else(|e| e.into_inner()))
}
#[derive(Default)]
struct OpenBox {
    name: String,
    start: usize,
    len: usize,
    count: usize,
    records: Vec<(String, usize, usize)>,
    selected: Option<usize>,
    payload: usize,
}
fn word(data: &[u8]) -> usize {
    u32::from_le_bytes(data[..4].try_into().unwrap()) as usize
}
impl OpenBox {
    fn observe(&mut self, part: ReadPart, game: &str, data: &[u8]) {
        let old = game == "sounan";
        let number = |p: &[u8]| if old { word(p).swap_bytes() } else { word(p) };
        let signature = match game {
            "green" => b"AOIBX11\0",
            "sounan" => b"AOIMY01\0",
            _ => b"AOIBOX8\0",
        };
        match part {
            ReadPart::Header if data.len() == 16 && data.starts_with(signature) => {
                self.count = number(&data[8..])
            }
            ReadPart::Records
                if self.count.saturating_mul(24) <= self.len
                    && ((old && data.len() == 24 && self.records.len() < self.count)
                        || (!old && data.len() == self.count * 24)) =>
            {
                self.records
                    .extend(data.as_chunks::<24>().0.iter().map(|r| {
                        let name = &r[..r[..16].iter().position(|&c| c == 0).unwrap_or(16)];
                        (
                            encoding_rs::SHIFT_JIS.decode(name).0.into_owned(),
                            number(&r[16..]),
                            number(&r[20..]),
                        )
                    }));
            }
            ReadPart::Payload => {
                if let Some(i) = self.selected
                    && self.records[i].2 == data.len() + 16
                {
                    self.payload = data.as_ptr() as usize
                }
            }
            _ => {}
        }
    }
    fn seek(&mut self, pos: usize) {
        self.selected = self.records.iter().position(|(_, off, size)| {
            self.start.checked_add(*off) == Some(pos) && off.saturating_add(*size) <= self.len
        });
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Origin {
    pub key: String,
    pub source: String,
}
type Lines = Vec<Origin>;
struct Pool {
    entry: String,
    code: usize,
    fields: HashMap<usize, usize>,
}
#[derive(Default)]
struct Tracker {
    files: HashMap<usize, OpenBox>,
    glyph: crate::glyph::Events,
    allocations: HashMap<usize, usize>,
    pools: HashMap<usize, Pool>,
    handles: HashMap<usize, Lines>,
    buffers: HashMap<usize, Lines>,
    // AoiString storage can move. Drop each borrowed pointer on the next mutation.
    borrowed: HashMap<usize, usize>,
    sprites: HashMap<usize, (usize, Lines)>,
}
impl Tracker {
    fn unborrow(&mut self, h: usize) {
        if let Some(p) = self.borrowed.remove(&h) {
            self.buffers.remove(&p);
        }
    }
    fn free(&mut self, p: usize) {
        self.glyph.free(p);
        self.allocations.remove(&p);
        self.pools.remove(&p);
        self.buffers.remove(&p);
    }
    // Validate the completed pointer table before publishing the pool.
    unsafe fn loaded(&mut self, file: OpenBox, event: usize) -> Option<()> {
        let ordinal = file.selected?;
        let (entry, _, size) = &file.records[ordinal];
        let base = file.payload;
        let capacity = *self.allocations.get(&base)?;
        let payload = size.checked_sub(16)?;
        unsafe {
            let count = field(event, 0x28);
            let code = field(event, 0x24);
            if field(event, 0x18) != ordinal
                || field(event, 0x30) != base
                || field(event, 0x34) != base + payload
                || code > payload
                || payload.checked_add(count.checked_mul(4)?)? != capacity
            {
                return None;
            }
            let data = std::slice::from_raw_parts(base as *const u8, payload);
            let mut cursor = code;
            let mut fields = HashMap::new();
            for id in 0..count {
                let ptr = field(base + payload, 4 * id);
                if ptr != base + cursor {
                    return None;
                }
                cursor += data.get(cursor..)?.iter().position(|&c| c == 0)? + 1;
                fields.insert(ptr, id);
            }
            if cursor != payload {
                return None;
            }
            self.pools.insert(
                base,
                Pool {
                    entry: format!("{}/{entry}", file.name),
                    code,
                    fields,
                },
            );
        }
        Some(())
    }
    unsafe fn origin(&self, event: usize, src: usize) -> Option<Origin> {
        unsafe {
            let base = field(event, 0x30);
            let Pool {
                entry,
                code,
                fields,
            } = self.pools.get(&base)?;
            let id = *fields.get(&src)?;
            let pc = field(event, 0x38).checked_sub(2)?;
            let mut key = format!("{entry}#{id}");
            if pc.checked_add(2)? <= *code
                && ((base + pc) as *const u16).read_unaligned() as usize == id
            {
                key.push_str(&format!("@{pc}"));
            }
            Some(Origin {
                key,
                source: decode(src),
            })
        }
    }
}
unsafe fn field(base: usize, offset: usize) -> usize {
    unsafe { ((base + offset) as *const usize).read_unaligned() }
}
pub(crate) unsafe fn decode(p: usize) -> String {
    let bytes = unsafe { CStr::from_ptr(p as *const i8) }.to_bytes();
    encoding_rs::SHIFT_JIS.decode(bytes).0.into_owned()
}

// Forward caller context to the matching import adapter.
macro_rules! imports {
    ($( $hook:ident $body:ident $original:ident ($($arg:ident),*) $dll:literal $symbol:literal; )*)=>{
        $(
            static $original:AtomicUsize=AtomicUsize::new(0);
            #[unsafe(naked)]
            unsafe extern "system" fn $hook($($arg:Word),*)->Word{
                core::arch::naked_asm!("push ebp","push dword ptr [esp+4]","jmp {}",sym $body)
            }
        )*
        pub unsafe fn install(module:*mut u8,ags:*mut u8,layout:&Adm,enable:bool){
            unsafe{
                BASE.store(module as usize,Ordering::Release);
                AGS.store(if layout.game=="dragon"{ags as usize}else{0},Ordering::Release);
                $(
                    let slot=layout.imports.$hook;
                    let dll=GetModuleHandleA($dll.as_ptr().cast());
                    let name=if layout.game!="dragon" && stringify!($hook)=="sprite"{c"_AgsSpriteCreateText@24"}else{$symbol};
                    if slot!=0 && let Some(f)=GetProcAddress(dll,name.as_ptr().cast()){
                        $original.store(f as usize,Ordering::Release);
                        crate::input::patch(module.add(slot).cast(),f as usize,$hook as *const () as usize,enable);
                    }
                )*
                if !enable{with(|s|*s=Tracker::default());AGS.store(0,Ordering::Release);}
            }
        }
    }
}
imports! {
    open on_open OPEN (path,meta) c"AGS.dll" c"_AgsFileSystemCreateFile@8";
    read on_read READ (h,p,n,done,ov) c"kernel32.dll" c"ReadFile";
    seek on_seek SEEK (h,pos,high,mode) c"kernel32.dll" c"SetFilePointer";
    close on_close CLOSE (h) c"kernel32.dll" c"CloseHandle";
    alloc on_alloc ALLOC (n) c"AoiLib.dll" c"_AoiMemoryAlloc@4";
    free on_free FREE (p) c"AoiLib.dll" c"_AoiMemoryFree@4";
    copy on_copy COPY (h,src) c"AoiLib.dll" c"_AoiStringCpy@8";
    cat on_cat CAT (h,src) c"AoiLib.dll" c"_AoiStringCatBack@8";
    get on_get GET (h) c"AoiLib.dll" c"_AoiStringGet@4";
    last on_last LAST (h) c"AoiLib.dll" c"_AoiStringLast@4";
    strncpy on_strncpy STRNCPY (dest,src,n) c"AoiLib.dll" c"_AoiStrncpy@12";
    sprite on_sprite SPRITE (src,a,b,c,d,e) c"AGS.dll" c"_AgsSpriteCreatText@24";
    token on_token TOKEN (src,sep,index,dest,n) c"AoiLib.dll" c"_AoiStrtoknGet@20";
    strcpy on_strcpy STRCPY (dest,src,n) c"AoiLib.dll" c"_AoiStrcpy@12";
}
macro_rules! call {
    ($original:ident,$($arg:ident),*)=>{{
        let f:extern "system" fn($($arg:Word),*)->Word=unsafe{std::mem::transmute($original.load(Ordering::Acquire))};
        f($($arg),*)
    }}
}
fn at(ret: usize, field: impl FnOnce(&Sites) -> usize) -> bool {
    LAYOUT.as_ref().is_some_and(|layout| {
        let rva = field(&layout.sites);
        rva != 0 && ret.wrapping_sub(BASE.load(Ordering::Acquire)) == rva
    })
}
extern "system" fn on_open(_: usize, r: usize, path: usize, meta: usize) -> usize {
    let h = call!(OPEN, path, meta);
    if at(r, |s| s.open) && h != usize::MAX {
        let name = unsafe { decode(path) }
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if name.ends_with(".box") {
            let (start, len) = unsafe { (field(meta, 0x13), field(meta, 0x17)) };
            with(|s| {
                s.files.insert(
                    h,
                    OpenBox {
                        name,
                        start,
                        len,
                        ..Default::default()
                    },
                )
            });
            diag::count("script_box_opened");
        }
    }
    h
}
extern "system" fn on_read(
    _: usize,
    r: usize,
    h: usize,
    p: usize,
    n: usize,
    done: usize,
    ov: usize,
) -> usize {
    let ok = call!(READ, h, p, n, done, ov);
    if ok != 0 && ov == 0 && done != 0 && p != 0 && unsafe { field(done, 0) } == n {
        let Some(layout) = LAYOUT.as_ref() else {
            return ok;
        };
        let part = if at(r, |s| s.header) {
            ReadPart::Header
        } else if at(r, |s| s.records) {
            ReadPart::Records
        } else if at(r, |s| s.payload) {
            ReadPart::Payload
        } else {
            return ok;
        };
        with(|s| {
            if let Some(file) = s.files.get_mut(&h) {
                if matches!(part, ReadPart::Payload) && layout.game != "dragon" {
                    // Only the buffer identity and the successful read length cross here.
                    if let Some(i) = file.selected {
                        let (name, _, size) = &file.records[i];
                        let old = layout.game == "sounan";
                        if n + if old { 0 } else { 16 } == *size
                            && let Some(&capacity) = s.allocations.get(&p)
                            && capacity >= n
                        {
                            s.glyph
                                .bind(p, n, capacity, format!("{}/{name}", file.name), old);
                            diag::count("script_entry_loaded");
                        }
                    }
                    return;
                }
                file.observe(part, &layout.game, unsafe {
                    std::slice::from_raw_parts(p as *const u8, n)
                });
            }
        });
    }
    ok
}
extern "system" fn on_seek(
    _: usize,
    r: usize,
    h: usize,
    pos: usize,
    high: usize,
    mode: usize,
) -> usize {
    let offset = call!(SEEK, h, pos, high, mode);
    if at(r, |s| s.seek) {
        with(|s| {
            if let Some(f) = s.files.get_mut(&h) {
                f.seek(offset)
            }
        });
    }
    offset
}
extern "system" fn on_close(frame: usize, r: usize, h: usize) -> usize {
    with(|s| {
        if let Some(file) = s.files.remove(&h)
            && AGS.load(Ordering::Acquire) != 0
            && at(r, |s| s.loaded)
        {
            unsafe {
                if s.loaded(file, field(frame, 0x14)).is_some() {
                    diag::count("script_entry_loaded");
                }
            }
        }
    });
    call!(CLOSE, h)
}
extern "system" fn on_alloc(_: usize, r: usize, n: usize) -> usize {
    let p = call!(ALLOC, n);
    if p != 0 {
        with(|s| {
            s.free(p);
            if at(r, |s| s.temporary) {
                s.glyph.temporary(p);
            }
            if at(r, |s| s.alloc) {
                s.allocations.insert(p, n);
            }
        });
    }
    p
}
extern "system" fn on_free(_: usize, _: usize, p: usize) -> usize {
    with(|s| s.free(p));
    call!(FREE, p)
}
extern "system" fn on_copy(frame: usize, r: usize, h: usize, src: usize) -> usize {
    with(|s| {
        s.unborrow(h);
        s.handles.remove(&h);
        if AGS.load(Ordering::Acquire) == 0
            && at(r, |s| s.copy)
            && let Some(o) = unsafe { s.glyph.green_origin(src) }
        {
            s.handles.insert(h, vec![o]);
        }
        if AGS.load(Ordering::Acquire) != 0
            && at(r, |s| s.copy)
            && let Some(o) = unsafe { s.origin(field(frame, 0xc), src) }
        {
            s.handles.insert(h, vec![o]);
        }
    });
    call!(COPY, h, src)
}
extern "system" fn on_get(_: usize, _: usize, h: usize) -> usize {
    let p = call!(GET, h);
    if p != 0 {
        with(|s| {
            s.unborrow(h);
            s.buffers.remove(&p);
            if let Some(lines) = s.handles.get(&h) {
                s.borrowed.insert(h, p);
                s.buffers.insert(p, lines.clone());
            }
        });
    }
    p
}
extern "system" fn on_last(_: usize, _: usize, h: usize) -> usize {
    with(|s| {
        s.unborrow(h);
        s.handles.remove(&h);
    });
    call!(LAST, h)
}
extern "system" fn on_cat(_: usize, r: usize, h: usize, src: usize) -> usize {
    with(|s| {
        s.unborrow(h);
        if at(r, |s| s.glyph) || at(r, |s| s.glyph_alt) {
            if let Some(o) = s.glyph.take(src) {
                s.handles.insert(h, vec![o]);
            }
        } else if (at(r, |s| s.append) || at(r, |s| s.append_alt))
            && let Some(lines) = s.buffers.get(&src)
        {
            s.handles.entry(h).or_default().extend_from_slice(lines)
        }
    });
    call!(CAT, h, src)
}
extern "system" fn on_strncpy(_: usize, _: usize, dest: usize, src: usize, n: usize) -> usize {
    let result = call!(STRNCPY, dest, src, n);
    with(|s| {
        let lines = s.buffers.get(&src).cloned();
        s.buffers.remove(&dest);
        if let Some(lines) = lines {
            s.buffers.insert(dest, lines);
        }
    });
    result
}
extern "system" fn on_strcpy(_: usize, r: usize, dest: usize, src: usize, n: usize) -> usize {
    let result = call!(STRCPY, dest, src, n);
    if at(r, |s| s.copied) && src != 0 {
        with(|s| s.glyph.copied(dest, src, || unsafe { decode(src) }));
    }
    result
}
extern "system" fn on_token(
    _: usize,
    r: usize,
    src: usize,
    sep: usize,
    index: usize,
    dest: usize,
    n: usize,
) -> usize {
    let offset = call!(TOKEN, src, sep, index, dest, n);
    if at(r, |s| s.token) {
        with(|s| {
            let o = if offset == usize::MAX {
                None
            } else if LAYOUT.as_ref().is_some_and(|v| v.game == "green") {
                s.buffers
                    .get(&src)
                    .and_then(|lines| lines.get(index))
                    .cloned()
            } else {
                src.checked_add(offset).and_then(|p| s.glyph.take(p))
            };
            s.glyph.token(dest, o);
        });
    }
    offset
}
extern "system" fn on_sprite(
    frame: usize,
    r: usize,
    src: usize,
    a: usize,
    b: usize,
    c: usize,
    d: usize,
    e: usize,
) -> usize {
    if AGS.load(Ordering::Acquire) == 0 {
        let origin = with(|s| s.buffers.get(&src).and_then(|lines| lines.first().cloned()));
        return crate::glyph::sprite(origin, src, || call!(SPRITE, src, a, b, c, d, e));
    }
    let id = call!(SPRITE, src, a, b, c, d, e);
    if id != 0 {
        with(|s| {
            // The engine splits the task text in place on LF or '|'. Each iteration
            // passes an interior pointer to a different sprite, including cache hits.
            let slot = id & 0xffff;
            s.sprites.remove(&slot);
            let lines = if at(r, |s| s.split) {
                let (base, index) = unsafe { (field(field(frame, 8), 4), field(frame - 0x10, 0)) };
                s.buffers
                    .get(&base)
                    .and_then(|lines| lines.get(index))
                    .map(|line| vec![line.clone()])
            } else {
                s.buffers.get(&src).cloned()
            };
            if let Some(lines) = lines {
                s.sprites.insert(slot, (id, lines));
                diag::count("context_resolved");
            } else {
                diag::count("context_unresolved");
            }
        });
    }
    id
}

// Verify each caller before identifying the current
// sprite, even when multiple instances share the same text object.
pub unsafe fn draw(frame: usize, ret: usize, buf: usize) -> Option<Origin> {
    let ags = AGS.load(Ordering::Acquire);
    let slots = &LAYOUT.as_ref()?.ags;
    if ags == 0 || ret != ags + slots.draw {
        return None;
    }
    unsafe {
        if field(frame, 4) != ags + slots.run {
            return None;
        }
        let run = field(frame, 0);
        if field(run, 4) != ags + slots.sprite {
            return None;
        }
        let sprite = field(field(run, 0) - 12, 0);
        let id = field(sprite, 4);
        let object = field(run, 0x14);
        if field(sprite, 0xa0) != object {
            return None;
        }
        let start = field(object, 0x38);
        let offset = buf.checked_sub(start)?;
        if offset > 65535 {
            return None;
        }
        let row = std::slice::from_raw_parts(start as *const u8, offset)
            .iter()
            .filter(|&&v| v == 10)
            .count();
        with(|s| {
            let (generation, lines) = s.sprites.get(&(id & 0xffff))?;
            if id != *generation {
                return None;
            }
            lines.get(row).cloned()
        })
    }
}

// A synthetic loaded event with two references to index zero. No game resources.
#[cfg(any(test, context_probe))]
pub fn fixture() -> [Origin; 4] {
    let mut tracker = Tracker::default();
    let mut event = [0usize; 16];

    let mut data = [0u8; 17];
    let base = data.as_mut_ptr() as usize;
    let src = base + 8;
    data[..8].copy_from_slice(&[0x30, 4, 0, 0, 0x30, 4, 0, 0]);
    data[8..12].copy_from_slice(&[0x82, 0xcd, 0x82, 0xa2]);
    data[13..].copy_from_slice(&src.to_le_bytes());
    event[9] = 8;
    event[10] = 1;
    event[12] = base;
    event[13] = base + 13;
    let ev = event.as_mut_ptr() as usize;
    let load = |tracker: &mut Tracker, name: &str| {
        let mut file = OpenBox {
            name: format!("{name}.box"),
            start: 100,
            len: 69,
            ..Default::default()
        };
        file.observe(ReadPart::Header, "dragon", b"AOIBOX8\0\x01\0\0\0\0\0\0\0");
        let mut record = [0u8; 24];
        record[..name.len()].copy_from_slice(name.as_bytes());
        record[16] = 40;
        record[20] = 29;
        file.observe(ReadPart::Records, "dragon", &record);
        file.seek(140);
        file.observe(ReadPart::Payload, "dragon", &data[..13]);
        tracker.allocations.insert(base, data.len());
        unsafe {
            tracker.loaded(file, ev).unwrap();
        }
    };
    load(&mut tracker, "first");
    let at = |t: &Tracker, pc: usize| unsafe {
        ((ev + 0x38) as *mut usize).write(pc + 2);
        t.origin(ev, src).unwrap()
    };
    let a = at(&tracker, 2);
    let b = at(&tracker, 6);
    tracker.free(base);
    assert!(unsafe { tracker.origin(ev, src) }.is_none());
    load(&mut tracker, "second");
    [a, b, at(&tracker, 2), at(&tracker, 6)]
}
#[test]
fn pool_use_and_reuse() {
    let cases = fixture();
    assert!(cases.iter().all(|o| o.source == "はい"));
    assert_eq!(
        cases.map(|o| o.key),
        [
            "first.box/first#0@2",
            "first.box/first#0@6",
            "second.box/second#0@2",
            "second.box/second#0@6"
        ]
    );
}

#[test]
fn free_adapter_expires_only_the_released_owner() {
    extern "system" fn release(p: usize) -> usize {
        p
    }
    FREE.store(release as *const () as usize, Ordering::Release);
    with(|s| {
        for ptr in [100, 200] {
            s.allocations.insert(ptr, 64);
            s.pools.insert(
                ptr,
                Pool {
                    entry: ptr.to_string(),
                    code: 8,
                    fields: HashMap::from([(ptr + 8, 0)]),
                },
            );
            s.buffers.insert(ptr, Vec::new());
        }
    });
    assert_eq!(on_free(0, 0, 100), 100);
    with(|s| {
        assert!(
            !s.pools.contains_key(&100)
                && !s.buffers.contains_key(&100)
                && !s.allocations.contains_key(&100)
        );
        assert!(
            s.pools.contains_key(&200)
                && s.buffers.contains_key(&200)
                && s.allocations.contains_key(&200)
        );
        s.free(200);
    });
    FREE.store(0, Ordering::Release);
}
