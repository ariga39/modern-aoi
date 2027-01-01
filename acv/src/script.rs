//! Join synchronous BOX reads by extent. No script payload is inspected.
use crate::{log, tick};
use std::{
    cell::RefCell,
    collections::HashMap,
    fs::File,
    io::{Read, Seek, SeekFrom},
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicU32, Ordering},
    },
};
use windows_sys::Win32::Storage::FileSystem::GetFinalPathNameByHandleW;

#[derive(Clone, Debug, PartialEq, Default)]
pub enum Context {
    #[default]
    Unknown,
    Ambiguous(usize),
    Entry(String),
}
thread_local! {static CURRENT:RefCell<Context>=const{RefCell::new(Context::Unknown)};}
pub fn current() -> Context {
    CURRENT.with_borrow(Clone::clone)
}
struct Directory {
    entries: Vec<(u32, u32, String)>,
}
struct Tracked {
    position: u32,
    archive: Vec<aoi_assets::vf2::Entry>,
    active: Option<(u32, Directory)>,
}
static FILES: LazyLock<Mutex<HashMap<u32, Tracked>>> = LazyLock::new(Default::default);
fn be(data: &[u8]) -> u32 {
    u32::from_be_bytes(data[..4].try_into().unwrap())
}
impl Directory {
    fn parse(mut file: impl Read, name: &str, start: u32, len: u32) -> Option<Self> {
        let mut header = [0; 24];
        if len < 24 {
            return None;
        }
        file.read_exact(&mut header).ok()?;
        if &header[..16] != b"A\0O\0I\0M\0Y\x000\x001\0\0\0" {
            return None;
        }
        let count = be(&header[16..]);
        if !(1..=4096).contains(&count) || 24 + count * 40 > len {
            return None;
        }
        let mut entries = Vec::new();
        let mut last = 24 + count * 40;
        for _ in 0..count {
            let mut row = [0; 40];
            file.read_exact(&mut row).ok()?;
            let units: Vec<_> = row[..32]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| u16::from_le_bytes(*p))
                .take_while(|&c| c != 0)
                .collect();
            let entry = String::from_utf16(&units).ok()?.to_lowercase();
            let offset = be(&row[32..]);
            let end = offset.checked_add(be(&row[36..]))?;
            if entry.is_empty()
                || entry.contains(['/', '\\', '#', '@', '\t'])
                || offset < last
                || end > len
            {
                return None;
            }
            last = end;
            entries.push((
                start.checked_add(offset)?,
                start.checked_add(end)?,
                format!("{name}/{entry}"),
            ));
        }
        Some(Self { entries })
    }
    fn select(&self, begin: u32, end: u32) -> Context {
        if self
            .entries
            .first()
            .is_some_and(|(offset, _, _)| end <= *offset)
        {
            return Context::Unknown;
        }
        let mut hits = self
            .entries
            .iter()
            .filter(|(a, b, _)| *a < end && begin < *b);
        let Some((a, b, key)) = hits.next() else {
            return Context::Unknown;
        };
        let count = 1 + hits.count();
        if count > 1 || end > *b || begin < *a && (self.entries.len() != 1 || end != *b) {
            return Context::Ambiguous(count);
        }
        Context::Entry(key.clone())
    }
}
pub fn file_path(handle: u32) -> Option<PathBuf> {
    let mut path = [0; 1024];
    let n = unsafe { GetFinalPathNameByHandleW(handle as _, path.as_mut_ptr(), path.len() as _, 0) }
        as usize;
    if n == 0 || n >= path.len() {
        return None;
    }
    Some(PathBuf::from(std::ffi::OsString::from_wide(&path[..n])))
}
fn directory(handle: u32, name: &str, start: u32, len: u32) -> Option<Directory> {
    let path = file_path(handle)?;
    let mut f = File::open(path).ok()?;
    if u64::from(start) + u64::from(len) > f.metadata().ok()?.len() {
        return None;
    }
    f.seek(SeekFrom::Start(start as _)).ok()?;
    Directory::parse(f.take(len.into()), name, start, len)
}
pub fn open(h: u32, name: &str, extent: Option<[u32; 2]>) {
    close(h);
    tick!(script_box_opened);
    if let Some([start, len]) = extent
        && let Some(d) = directory(h, name, start, len)
    {
        log(format_args!(
            "box_directory\t{name}\tentries={}",
            d.entries.len()
        ));
        FILES.lock().unwrap().insert(
            h,
            Tracked {
                position: start,
                archive: vec![],
                active: Some((start, d)),
            },
        );
    }
}
pub fn archive(h: u32) {
    close(h);
    let Some(path) = file_path(h) else { return };
    let Ok(f) = File::open(path) else { return };
    let Ok(meta) = f.metadata() else { return };
    let Ok(index) = aoi_assets::vf2::Index::read(f, meta.len()) else {
        return;
    };
    if index.list {
        return;
    }
    log(format_args!(
        "box_archive\tentries={}\th={h:x}",
        index.entries.len()
    ));
    FILES.lock().unwrap().insert(
        h,
        Tracked {
            position: 0,
            archive: index.entries,
            active: None,
        },
    );
}
impl Tracked {
    fn select(&mut self, h: u32, start: u32, end: u32) -> Context {
        if !self.archive.is_empty() {
            let mut hits = self.archive.iter().filter(|e| {
                let (base, len) = e.extent();
                base < end && start < base + len
            });
            let Some(e) = hits.next() else {
                return Context::Unknown;
            };
            let (base, len) = e.extent();
            let count = 1 + hits.count();
            if count > 1 || start < base || end > base + len {
                return Context::Ambiguous(count);
            }
            if self.active.as_ref().map(|a| a.0) != Some(base) {
                let name = e.name.to_lowercase();
                if !name.ends_with(".box") || name.contains(['/', '\\', '\t', '\n', '\r']) {
                    return Context::Unknown;
                }
                let Some(d) = directory(h, &name, base, len) else {
                    return Context::Unknown;
                };
                tick!(script_box_opened);
                log(format_args!(
                    "box_directory\t{name}\tbase={base}\tentries={}",
                    d.entries.len()
                ));
                self.active = Some((base, d));
            }
        }
        self.active
            .as_ref()
            .map_or(Context::Unknown, |(_, d)| d.select(start, end))
    }
}
pub fn close(handle: u32) {
    FILES.lock().unwrap().remove(&handle);
}
static SEEKS: AtomicU32 = AtomicU32::new(0);
static SKIPS: AtomicU32 = AtomicU32::new(0);
fn sample(n: &AtomicU32) -> bool {
    n.fetch_add(1, Ordering::Relaxed) < 32
}
pub fn seek(h: u32, pos: u32) {
    if let Some(d) = FILES.lock().unwrap().get_mut(&h) {
        d.position = pos;
        if sample(&SEEKS) {
            log(format_args!("box_seek\th={h:x}\t{pos}"))
        }
    }
}
pub fn tracked(h: u32) -> bool {
    FILES.lock().unwrap().contains_key(&h)
}
pub fn read<const SAMPLE: bool>(h: u32, bytes: u32, buf: u32, caller: u32) {
    if bytes == 0 {
        return;
    }
    let mut files = FILES.lock().unwrap();
    let Some(dir) = files.get_mut(&h) else { return };
    let start = dir.position;
    dir.position = start.saturating_add(bytes);
    let context = dir.select(h, start, dir.position);
    drop(files);
    let key = match &context {
        Context::Entry(key) => Some(key.as_str()),
        _ => None,
    };
    crate::hooks::vm::read_span(buf, bytes, key.is_some());
    if SAMPLE {
        crate::hooks::offset::record(buf, bytes, key);
    }
    crate::hooks::provenance::record(buf, bytes, key, caller);
    if let Context::Entry(key) = &context {
        tick!(script_entry_loaded);
        log(format_args!(
            "script_read\t{key}\t{start}\t{bytes}\th={h:x}\ttid={}",
            unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }
        ));
    }
    // Directory probes can follow a payload read, even on a new handle.
    // Only a payload selection or a conflicting span changes the active key.
    if context == Context::Unknown {
        if sample(&SKIPS) {
            log(format_args!("box_read_skip\th={h:x}\t{start}\t{bytes}"))
        }
        return;
    }
    CURRENT.replace(context);
}
#[test]
fn ranges() {
    let mut buf = [0; 104];
    buf[..16].copy_from_slice(b"A\0O\0I\0M\0Y\x000\x001\0\0\0");
    buf[19] = 2;
    for (i, n) in b"ab".iter().copied().enumerate() {
        let pos = 24 + 40 * i;
        buf[pos] = n;
        buf[pos + 35] = 104 + 10 * i as u8;
        buf[pos + 39] = 10;
    }
    let d = Directory::parse(&buf[..], "a.box", 20, 124).unwrap();
    assert_eq!(d.select(124, 134), Context::Entry("a.box/a".into()));
    assert_eq!(d.select(134, 144), Context::Entry("a.box/b".into()));
    assert_eq!(d.select(130, 140), Context::Ambiguous(2));
    assert_eq!(d.select(20, 124), Context::Unknown);
    assert_eq!(d.select(20, 144), Context::Ambiguous(2));
    assert_eq!(d.select(134, 144), Context::Entry("a.box/b".into()));
    assert!(Directory::parse(&buf[..], "a.box", 20, 120).is_none());
}

#[test]
#[ignore = "Requires MODERN_AOI_GAMES_ROOT and MODERN_AOI_ACV_SCRIPT_GAMES"]
fn public_directories() {
    use std::os::windows::io::AsRawHandle;
    let games = PathBuf::from(std::env::var_os("MODERN_AOI_GAMES_ROOT").unwrap());
    let list =
        std::env::var("MODERN_AOI_ACV_SCRIPT_GAMES").expect("Set semicolon-separated game folders");
    for game in list.split(';').map(str::trim) {
        assert!(!game.is_empty());
        let f = File::open(games.join(game).join("box.vfs")).unwrap();
        let index = aoi_assets::vf2::Index::read(&f, f.metadata().unwrap().len()).unwrap();
        let h = f.as_raw_handle() as u32;
        archive(h);
        assert!(tracked(h));
        let mut checked = 0;
        for entry in index.entries {
            let name = entry.name.to_lowercase();
            if !name.ends_with(".box") {
                continue;
            }
            let (base, len) = entry.extent();
            let Some(d) = directory(h, &name, base, len) else {
                continue;
            };
            let previous = current();
            seek(h, base);
            read::<false>(h, d.entries[0].0 - base, 0, 0);
            assert_eq!(current(), previous);
            let mut pos = d.entries[0].0;
            for (start, end, key) in &d.entries {
                if start == end {
                    continue;
                }
                if *start != pos {
                    seek(h, *start);
                }
                read::<false>(h, end - start, 0, 0);
                assert_eq!(current(), Context::Entry(key.clone()));
                pos = *end;
                checked += 1;
            }
            if let [(start, end, key)] = d.entries.as_slice()
                && start < end
                && *end == base + len
            {
                seek(h, base);
                read::<false>(h, len, 0, 0);
                assert_eq!(current(), Context::Entry(key.clone()));
            }
        }
        close(h);
        assert!(checked > 0, "No readable BOX entries for {game}");
    }
}
