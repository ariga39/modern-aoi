//! Address observations only. A reused address does not establish script identity.
use super::*;
use std::collections::VecDeque;

#[derive(Default)]
struct Recent(VecDeque<(std::ops::Range<u32>, String)>);

impl Recent {
    fn record(&mut self, base: u32, len: u32, key: Option<&str>) {
        let Some(end) = base.checked_add(len) else {
            return;
        };
        if base == 0 || len == 0 {
            return;
        }
        self.0
            .retain(|(r, k)| Some(k.as_str()) != key && (r.end <= base || end <= r.start));
        if let Some(key) = key {
            self.0.push_front((base..end, key.to_owned()));
            self.0.truncate(8);
        }
    }

    fn locate(&self, ptr: u32) -> Option<(u32, &str)> {
        self.0
            .iter()
            .find(|(r, _)| r.contains(&ptr))
            .map(|(r, k)| (ptr - r.start, k.as_str()))
    }
}

static RECENT: Mutex<Recent> = Mutex::new(Recent(VecDeque::new()));

pub fn clear() {
    RECENT.lock().unwrap().0.clear()
}

pub fn enabled() -> bool {
    hd() && LOG.get().is_some()
}

pub fn record(base: u32, len: u32, key: Option<&str>, caller: u32) {
    if !enabled() {
        return;
    }
    RECENT.lock().unwrap().record(base, len, key);
    if key.is_some() {
        static READ: Samples = Samples::new();
        READ.observe("ReadFile", base, caller);
    }
}

fn origin(caller: u32) -> Option<String> {
    let mut module = std::ptr::null_mut();
    let flags =
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    if unsafe { GetModuleHandleExW(flags, caller as *const u16, &mut module) } == 0 {
        return None;
    }
    let rva = caller.checked_sub(module as u32)?;
    let path = module_path(module)?;
    Some(format!("{}+0x{rva:x}", path.file_name()?.to_string_lossy()))
}

// Separate quotas prevent startup copies from starving in-range observations.
pub struct Samples([AtomicU32; 2]);
impl Samples {
    pub const fn new() -> Self {
        Self([const { AtomicU32::new(0) }; 2])
    }
    pub fn observe(&self, sym: &str, ptr: u32, caller: u32) {
        if !enabled() || self.0.iter().all(|n| n.load(Ordering::Relaxed) >= 64) {
            return;
        }
        let err = unsafe { GetLastError() };
        let recent = RECENT.lock().unwrap();
        let found = recent.locate(ptr);
        let hit = found.is_some();
        let count = &self.0[hit as usize];
        if count.load(Ordering::Relaxed) < 64 && count.fetch_add(1, Ordering::Relaxed) < 64 {
            let (offset, ctx) = found.map_or_else(
                || ("none".to_owned(), "none".to_owned()),
                |(delta, key)| (delta.to_string(), key.to_owned()),
            );
            drop(recent);
            let module = origin(caller).unwrap_or_else(|| "unknown".into());
            log(format_args!(
                "ptr_probe\t{sym}\tin_buf={hit}\toffset={offset}\tctx={ctx}\tcaller={module}"
            ));
        }
        unsafe { SetLastError(err) }
    }
}

#[test]
fn half_open_recent_reads() {
    let mut r = Recent::default();
    r.record(100, 10, Some("a"));
    assert_eq!(r.locate(99), None);
    assert_eq!(r.locate(100), Some((0, "a")));
    assert_eq!(r.locate(109), Some((9, "a")));
    assert_eq!(r.locate(110), None);
    r.record(200, 10, Some("a"));
    assert_eq!(r.locate(100), None);
    r.record(209, 10, None);
    assert_eq!(r.locate(200), None);
    r.record(u32::MAX - 1, 5, Some("invalid"));
    assert!(r.0.is_empty());
    for i in 1..=9 {
        r.record(i, 1, Some(&i.to_string()))
    }
    assert_eq!(r.locate(1), None);
    assert_eq!(r.locate(2), Some((0, "2")));
}
