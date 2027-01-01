//! Provenance at the Green and Sounan glyph-cache boundary.
use crate::{diag, dragon::Origin};
use std::{cell::RefCell, collections::HashMap};

struct Event {
    entry: String,
    payload: usize,
    capacity: usize,
    sounan: bool,
}
#[derive(Default)]
pub struct Events {
    live: HashMap<usize, Event>,
    temporaries: HashMap<usize, usize>,
    copies: HashMap<usize, Origin>,
}
impl Events {
    pub fn bind(
        &mut self,
        base: usize,
        payload: usize,
        capacity: usize,
        entry: String,
        sounan: bool,
    ) {
        self.live.insert(
            base,
            Event {
                entry,
                payload,
                capacity,
                sounan,
            },
        );
    }
    pub fn free(&mut self, p: usize) {
        self.temporaries.remove(&p);
        self.copies.remove(&p);
        if self.live.remove(&p).is_some() {
            self.temporaries.retain(|_, base| *base != p);
            self.copies.clear();
        }
    }
    // Green reserves a table of x86 pointers immediately after the read.
    // Look up the exact public StringCpy argument, without scanning event bytes.
    pub unsafe fn green_origin(&self, src: usize) -> Option<Origin> {
        let (&base, e) = self
            .live
            .iter()
            .find(|(p, e)| !e.sounan && src.wrapping_sub(**p) < e.payload)?;
        let bytes = e.capacity.checked_sub(e.payload)?;
        if !bytes.is_multiple_of(4) {
            return None;
        }
        let table = (base + e.payload) as *const usize;
        let id = (0..bytes / 4).find(|&i| unsafe { table.add(i).read_unaligned() } == src)?;
        let source = unsafe { crate::dragon::decode(src) };
        Some(Origin {
            key: format!("{}#{id}", e.entry),
            source,
        })
    }
    // Sounan returns a standalone operand allocation. Only a unique live
    // event can own it. Never choose the newest of several script loads.
    pub fn temporary(&mut self, p: usize) {
        let mut events = self.live.iter().filter(|(_, e)| e.sounan);
        if let Some((&base, _)) = events.next() {
            if events.next().is_some() {
                diag::count("context_ambiguous");
                return;
            }
            self.temporaries.insert(p, base);
        }
    }
    pub fn copied(&mut self, dest: usize, src: usize, text: impl FnOnce() -> String) {
        self.copies.remove(&dest);
        if let Some(event) = self.temporaries.get(&src).and_then(|p| self.live.get(p)) {
            self.copies.insert(
                dest,
                Origin {
                    key: event.entry.clone(),
                    source: text(),
                },
            );
        }
    }
    pub fn take(&mut self, src: usize) -> Option<Origin> {
        self.copies.remove(&src)
    }
    pub fn token(&mut self, dest: usize, origin: Option<Origin>) {
        self.copies.remove(&dest);
        if let Some(o) = origin {
            self.copies.insert(dest, o);
        }
    }
}

// AGS compares the original tagged bytes before creating a glyph Cell.
// The same bytes can be cached for two different translation scopes.
use std::sync::{
    LazyLock, Mutex,
    atomic::{AtomicUsize, Ordering},
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
#[derive(Default)]
struct Request {
    origin: Option<Origin>,
    src: usize,
    scope: Option<String>,
}
thread_local! {
    static ACTIVE:RefCell<Request>=RefCell::default();
}
pub fn sprite(origin: Option<Origin>, src: usize, call: impl FnOnce() -> usize) -> usize {
    diag::count(if origin.is_some() {
        "context_resolved"
    } else {
        "context_unresolved"
    });
    let scope = origin.as_ref().and_then(|o| {
        let guard = crate::hooks::MAIN.try_lock().ok()?;
        guard
            .as_ref()?
            .translations
            .contextual
            .then(|| o.key.clone())
    });
    let saved = ACTIVE.replace(Request { origin, src, scope });
    let id = call();
    ACTIVE.replace(saved);
    id
}
pub fn active() -> Option<Origin> {
    ACTIVE.with_borrow(|r| r.origin.clone())
}

static CACHE: LazyLock<Mutex<HashMap<usize, String>>> = LazyLock::new(Default::default);
static ALLOC: AtomicUsize = AtomicUsize::new(0);
static COMPARE: AtomicUsize = AtomicUsize::new(0);
static FREE: AtomicUsize = AtomicUsize::new(0);
static STORE_SITE: AtomicUsize = AtomicUsize::new(0);
static COMPARE_SITE: AtomicUsize = AtomicUsize::new(0);

pub unsafe fn install(ags: *mut u8, slots: &aoi_assets::profile::AgsSlots, enable: bool) {
    unsafe {
        let aoi = GetModuleHandleA(c"AoiLib.dll".as_ptr().cast());
        STORE_SITE.store(ags.add(slots.store) as usize, Ordering::Release);
        COMPARE_SITE.store(ags.add(slots.compare) as usize, Ordering::Release);
        for (slot, name, target, hook) in [
            (
                slots.alloc,
                c"_AoiMemoryAlloc@4",
                &ALLOC,
                alloc as *const (),
            ),
            (slots.free, c"_AoiMemoryFree@4", &FREE, free as *const ()),
            (
                slots.strcmp,
                c"_AoiStrcmp@8",
                &COMPARE,
                compare as *const (),
            ),
        ] {
            if let Some(f) = GetProcAddress(aoi, name.as_ptr().cast()) {
                target.store(f as usize, Ordering::Release);
                crate::input::patch(ags.add(slot).cast(), f as usize, hook as usize, enable);
            }
        }
        if !enable {
            CACHE.lock().unwrap().clear();
        }
    }
}
#[unsafe(naked)]
extern "system" fn alloc(_: usize) -> usize {
    core::arch::naked_asm!("push dword ptr [esp]","jmp {}",sym on_alloc)
}
extern "system" fn on_alloc(caller: usize, n: usize) -> usize {
    let original: extern "system" fn(usize) -> usize =
        unsafe { std::mem::transmute(ALLOC.load(Ordering::Acquire)) };
    let p = original(n);
    if p != 0 && caller == STORE_SITE.load(Ordering::Acquire) {
        ACTIVE.with_borrow(|req| {
            if let Some(key) = &req.scope {
                CACHE.lock().unwrap().insert(p, key.clone());
            }
        });
    }
    p
}
extern "system" fn free(p: usize) -> usize {
    CACHE.lock().unwrap().remove(&p);
    let original: extern "system" fn(usize) -> usize =
        unsafe { std::mem::transmute(FREE.load(Ordering::Acquire)) };
    original(p)
}
#[unsafe(naked)]
extern "system" fn compare(_: usize, _: usize) -> i32 {
    core::arch::naked_asm!("push dword ptr [esp]","jmp {}",sym on_compare)
}
extern "system" fn on_compare(caller: usize, a: usize, b: usize) -> i32 {
    let original: extern "system" fn(usize, usize) -> i32 =
        unsafe { std::mem::transmute(COMPARE.load(Ordering::Acquire)) };
    let result = original(a, b);
    if result != 0 || caller != COMPARE_SITE.load(Ordering::Acquire) {
        return result;
    }
    ACTIVE.with_borrow(|req| {
        let map = CACHE.lock().unwrap();
        let scope = |p| {
            if p == req.src {
                req.scope.as_ref()
            } else {
                map.get(&p)
            }
        };
        i32::from(scope(a) != scope(b))
    })
}
#[cfg(any(test, context_probe))]
pub fn fixture(old: bool, second: bool) -> Origin {
    let mut e = Events::default();
    let mut data = [0u8; 9];
    data[..5].copy_from_slice(b"\x82\xcd\x82\xa2\0");
    let base = data.as_mut_ptr() as usize;
    data[5..].copy_from_slice(&base.to_le_bytes());
    let entry = if second {
        "south.box/gate.txt"
    } else {
        "north.box/hall.txt"
    };
    e.bind(base, 5, data.len(), entry.into(), old);
    let line = if old {
        e.temporary(100);
        e.copied(200, 100, || "はい".to_owned());
        e.take(200)
    } else {
        unsafe { e.green_origin(base) }
    };
    e.token(300, line);
    e.take(300).unwrap()
}
#[test]
fn owners_and_offsets() {
    assert_eq!(fixture(false, false).key, "north.box/hall.txt#0");
    assert_eq!(fixture(true, true).key, "south.box/gate.txt");
    let mut e = Events::default();
    e.bind(1, 10, 10, "a/b".into(), true);
    e.bind(2, 10, 10, "c/d".into(), true);
    e.temporary(10);
    e.copied(20, 10, || panic!("ambiguous operand"));
    assert!(e.take(20).is_none());
    e.free(2);
    e.temporary(10);
    e.copied(20, 10, || "はい".into());
    assert_eq!(e.take(20).unwrap().key, "a/b");
    e.free(1);
    e.bind(1, 10, 10, "c/d".into(), true);
    e.copied(20, 10, || panic!("stale operand"));
    assert!(e.take(20).is_none());
}
