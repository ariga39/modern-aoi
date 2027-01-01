//! Opt-in, in-process data correlation. No candidate feeds translation.
use super::*;
#[path = "ui_dump.rs"]
pub(super) mod ui_dump;
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

struct Main {
    timestamp: u32,
    name: String,
    base: u32,
    size: u32,
    data: Vec<(u32, u32)>,
}
static MAIN: OnceLock<Main> = OnceLock::new();
static CALLS: AtomicU32 = AtomicU32::new(0);

fn region(p: u32, writable: bool) -> Option<MEMORY_BASIC_INFORMATION> {
    let mut info = MEMORY_BASIC_INFORMATION::default();
    if p < 65536
        || unsafe { VirtualQuery(p as _, &mut info, size_of::<MEMORY_BASIC_INFORMATION>()) } == 0
        || info.State != MEM_COMMIT
        || !(matches!(info.Protect, PAGE_READWRITE | PAGE_WRITECOPY)
            || !writable && info.Protect == PAGE_READONLY)
    {
        return None;
    }
    Some(info)
}

fn available(p: u32, info: &MEMORY_BASIC_INFORMATION) -> Option<usize> {
    (info.BaseAddress as usize)
        .checked_add(info.RegionSize)?
        .checked_sub(p as usize)
}

// Check every region before copying. Never directly dereference a candidate.
pub(super) fn checked(mut p: u32, mut out: &mut [u8], write: bool) -> Option<()> {
    while !out.is_empty() {
        let n = available(p, &region(p, write)?)?.min(out.len());
        if n == 0 || !copy(p, out.as_mut_ptr().cast(), n) {
            return None;
        }
        p = p.checked_add(n as u32)?;
        out = &mut out[n..];
    }
    Some(())
}

fn data_section(flags: u32, name: &[u8]) -> bool {
    flags & 0x2000_0000 == 0 && flags & 0xc000_0000 != 0 && !name.starts_with(b".text")
}
fn main_image(module: *mut c_void, mut ui: Option<&mut Vec<ui_dump::Section>>) -> Option<Main> {
    let base = module as u32;
    let name = module_path(module)?.file_name()?.to_str()?.to_owned();
    let mut header = [0; 4096];
    checked(base, &mut header, false)?;
    let word = |i: usize| {
        Some(u32::from_le_bytes(
            header.get(i..i.checked_add(4)?)?.try_into().ok()?,
        ))
    };
    let nt = word(60)? as usize;
    if word(0)? as u16 != 0x5a4d
        || !(64..=header.len() - 120).contains(&nt)
        || word(nt)? != 0x4550
        || word(nt + 4)? as u16 != 0x14c
        || word(nt + 24)? as u16 != 0x10b
    {
        return None;
    }
    let ts = word(nt + 8)?;
    let size = word(nt + 80)?;
    base.checked_add(size)?;
    let start = nt + 24 + (word(nt + 20)? as u16 as usize);
    let count = (word(nt + 4)? >> 16) as usize;
    if start + count * 40 > word(nt + 84)? as usize || start + count * 40 > header.len() {
        return None;
    }
    let mut data = Vec::new();
    for i in 0..count {
        let s = start + 40 * i;
        let flags = word(s + 36)?;
        let (rva, len) = (word(s + 12)?, word(s + 8)?);
        if data_section(flags, &header[s..s + 8])
            && rva >= word(nt + 84)?
            && len > 0
            && rva.checked_add(len)? <= size
        {
            if flags & 0x8000_0000 != 0 {
                data.push((rva, len));
            }
            if let Some(list) = &mut ui {
                list.push(ui_dump::Section {
                    rva,
                    len,
                    name: header[s..s + 8].try_into().ok()?,
                });
            }
        }
    }
    let ranges = data
        .iter()
        .map(|(r, n)| format!("0x{r:x}:0x{n:x}"))
        .collect::<Vec<_>>()
        .join(",");
    log(format_args!(
        "main_pe\t{name}\tts=0x{ts:08x}\tsoi=0x{size:x}\tdata_ranges={ranges}"
    ));
    Some(Main {
        timestamp: ts,
        name,
        base,
        size,
        data,
    })
}

pub(super) fn init(module: *mut c_void) {
    if !hd() && !crate::harness::enabled() {
        return;
    }
    let probe =
        provenance::enabled() && std::env::var("MODERN_AOI_OFFSET_PROBE").as_deref() == Ok("1");
    let layout = config::get().script_vm;
    let dump = provenance::enabled() && std::env::var("MODERN_AOI_UI_DUMP").as_deref() == Ok("1");
    let mut sections = Vec::new();
    if (probe || layout.is_some() || dump)
        && let Some(main) = main_image(module, dump.then_some(&mut sections))
    {
        if dump {
            ui_dump::arm(main.base, sections);
        }
        if let Some(v) = layout {
            vm::init(
                v,
                main.base,
                main.name.clone(),
                main.timestamp,
                main.size,
                &main.data,
            );
        }
        if probe {
            let _ = MAIN.set(main);
        }
    }
}
pub(super) fn active() -> bool {
    MAIN.get().is_some()
}

pub(super) fn data() -> Option<(u32, &'static [(u32, u32)])> {
    MAIN.get().map(|m| (m.base, m.data.as_slice()))
}

pub(super) fn heap(p: u32) -> bool {
    region(p, true).is_some_and(|m| m.Type == MEM_PRIVATE)
}

// Visit only contiguous readable portions of the original image mapping.
pub(super) fn visit(base: u32, rva: u32, len: u32, writable: bool, mut f: impl FnMut(u32, u32)) {
    let end = rva + len;
    let mut pos = rva;
    while pos < end {
        let p = base + pos;
        if let Some(info) = region(p, writable)
            && info.AllocationBase as u32 == base
            && let Some(n) = available(p, &info)
            && n > 0
        {
            let n = (end - pos).min(n as u32);
            f(pos, n);
            pos += n;
        } else {
            pos += (end - pos).min(4096 - p % 4096);
        }
    }
}

struct Payload {
    base: u32,
    len: u32,
    key: String,
    bytes: Vec<u8>,
}
thread_local! {static CURRENT:RefCell<Option<Payload>>=const{RefCell::new(None)};}
pub(crate) fn record(base: u32, len: u32, key: Option<&str>) {
    CURRENT.with_borrow_mut(|slot| {
        let Some(end) = base.checked_add(len) else {
            return;
        };
        if key.is_some()
            || slot
                .as_ref()
                .is_some_and(|s| base < s.base + s.len && s.base < end)
        {
            *slot = None
        }
        if let Some(key) = key
            && CALLS.load(Ordering::Relaxed) < 32
        {
            let mut bytes = vec![0; len.min(512 * 1024) as usize];
            if checked(base, &mut bytes, true).is_some() {
                *slot = Some(Payload {
                    base,
                    len,
                    key: key.to_owned(),
                    bytes,
                });
            }
        }
    })
}

fn source(p: u32) -> Option<Vec<u8>> {
    let mut text = Vec::new();
    let mut buf = [0; 256];
    let mut addr = p;
    while text.len() < 2048 {
        let n = available(addr, &region(addr, false)?)?.min(buf.len()) & !1;
        if n == 0 || !copy(addr, buf.as_mut_ptr().cast(), n) {
            return None;
        }
        for &pair in buf[..n].as_chunks::<2>().0 {
            if pair == [0, 0] {
                let s = String::from_utf16(&text).ok()?;
                let body = text::split(&s).1;
                if body.trim().is_empty() {
                    return None;
                }
                return Some(body.encode_utf16().flat_map(u16::to_le_bytes).collect());
            }
            text.push(u16::from_le_bytes(pair));
        }
        addr = addr.checked_add(n as u32)?;
    }
    None
}

fn expected(bytes: &[u8], needle: &[u8]) -> Vec<u32> {
    bytes
        .windows(needle.len())
        .enumerate()
        .filter(|(_, s)| *s == needle)
        .take(8)
        .map(|(i, _)| i as u32)
        .collect()
}

// PUSHAD layout followed by the original return address and first argument.
#[repr(C)]
pub(super) struct Frame {
    edi: u32,
    esi: u32,
    ebp: u32,
    esp: u32,
    ebx: u32,
    edx: u32,
    ecx: u32,
    eax: u32,
    caller: u32,
    text: u32,
}

pub(super) extern "system" fn observe(frame: &Frame, text: u32) {
    let err = unsafe { GetLastError() };
    if let Some(main) = MAIN.get()
        && (main.base..main.base + main.size).contains(&frame.caller)
        && CALLS.load(Ordering::Relaxed) < 32
    {
        CURRENT.with_borrow(|slot| {
            if let Some(payload) = slot
                && matches!(script::current(),script::Context::Entry(k) if k==payload.key)
                && let Some(body) = source(text)
            {
                let seq = CALLS.fetch_add(1, Ordering::Relaxed) + 1;
                if seq <= 32 {
                    scan(main, frame, payload, &body, seq)
                }
            }
        })
    }
    unsafe { SetLastError(err) }
}

struct Search<'a> {
    payload: &'a Payload,
    expected: Vec<u32>,
    width: u32,
    strong: Vec<String>,
    near: Vec<String>,
    seen: HashSet<u32>,
    start: Instant,
    checks: usize,
}

impl Search<'_> {
    fn expired(&self) -> bool {
        self.checks >= 4096 || self.start.elapsed() >= Duration::from_millis(5)
    }
    fn candidate(&self, v: u32) -> Option<u32> {
        self.expected
            .iter()
            .copied()
            .find(|&e| e >= 64 && (e - 32..=e + self.width + 64).contains(&v))
    }
    fn direct(&self, v: u32) -> bool {
        (self.payload.base..=self.payload.base + self.payload.len).contains(&v)
            || v >= 256 && v == self.payload.len
    }
    fn inspect(&mut self, loc: &str, words: &[u32], bias: u32, child: bool, global: bool) {
        if child && global && !words.iter().any(|&v| self.direct(v)) {
            return;
        }
        let mut near = 0;
        for (i, &v) in words.iter().enumerate() {
            let pos = bias + i as u32 * 4;
            if self.strong.len() < 127 && self.direct(v) {
                let kind = if v == self.payload.len {
                    format!("len={v}")
                } else {
                    format!("delta={}", v - self.payload.base)
                };
                let window = &words[i.saturating_sub(8)..(i + 9).min(words.len())];
                let mut row = format!("loc={loc}+0x{pos:x}\t{kind}");
                if child || v == self.payload.len {
                    row.push_str(&format!("\twindow={window:x?}"));
                }
                if child && global {
                    let offsets = words
                        .iter()
                        .enumerate()
                        .filter_map(|(j, &x)| {
                            self.candidate(x).map(|e| format!("+0x{:x}:{x}/{e}", j * 4))
                        })
                        .take(8)
                        .collect::<Vec<_>>();
                    row.push_str(&format!("\tpc={}", offsets.join(",")));
                }
                self.strong.push(row);
            } else if near < 8
                && self.near.len() < 96
                && let Some(exp) = self.candidate(v)
            {
                self.near
                    .push(format!("loc={loc}+0x{pos:x}\tval={v}\texp={exp}"));
                near += 1;
            }
        }
    }

    fn follow(&mut self, loc: &str, words: &[u32], bias: u32, global: bool) {
        for (i, &obj) in words.iter().enumerate() {
            if obj < 65536 || !global && !self.seen.insert(obj) {
                continue;
            }
            if self.expired() {
                return;
            }
            self.checks += 1;
            let Some(info) = region(obj, true) else {
                continue;
            };
            if info.Type == MEM_IMAGE || global && info.Type != MEM_PRIVATE {
                continue;
            }
            let mut buf = [0u32; 128];
            let n = (available(obj, &info).unwrap_or(0) / 4).min(if global { 64 } else { 128 });
            if n == 0 || !copy(obj, buf.as_mut_ptr().cast(), 4 * n) {
                continue;
            }
            let path = format!("{loc}+0x{:x}->", bias + i as u32 * 4);
            self.inspect(&path, &buf[..n], 0, true, global);
        }
    }
    fn globals(&mut self, main: &Main) {
        let mut buf = [0u32; 4096];
        // Prioritize direct static slots before spending the remaining
        // budget on heap pointers. Keep only the location and pointer.
        let mut objects = Vec::new();
        self.seen.clear();
        for &(rva, len) in &main.data {
            let mut pos = rva;
            let end = rva + len;
            while pos < end && !self.expired() {
                let p = main.base + pos;
                let Some(info) = region(p, true) else {
                    pos += (end - pos).min(4096 - p % 4096);
                    continue;
                };
                let n =
                    (available(p, &info).unwrap_or(0).min((end - pos) as usize) / 4).min(buf.len());
                if n == 0 {
                    break;
                }
                if info.AllocationBase as u32 == main.base
                    && copy(p, buf.as_mut_ptr().cast(), n * 4)
                {
                    self.inspect("data", &buf[..n], pos, false, true);
                    for (i, &obj) in buf[..n].iter().enumerate() {
                        if objects.len() >= 4096 {
                            break;
                        }
                        if obj >= 65536 && self.seen.insert(obj) {
                            objects.push((pos + i as u32 * 4, obj));
                        }
                    }
                }
                pos += n as u32 * 4;
            }
        }
        self.seen.clear();
        for (rva, obj) in objects {
            if self.expired() {
                break;
            }
            self.follow("data", &[obj], rva, true);
        }
    }
}

fn scan(main: &Main, f: &Frame, payload: &Payload, body: &[u8], seq: u32) {
    let offsets = expected(&payload.bytes, body);
    let preview = char::decode_utf16(
        body.as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_le_bytes),
    )
    .flatten()
    .take(24)
    .collect::<String>();
    let headers = offsets
        .iter()
        .copied()
        .filter(|&off| off >= 3 && payload.bytes[off as usize - 3..off as usize - 1] == [2, 0x88])
        .map(|off| off - 3)
        .collect::<Vec<_>>();
    let mut search = Search {
        payload,
        expected: offsets,
        width: body.len() as u32,
        strong: vec![],
        near: vec![],
        seen: HashSet::new(),
        start: Instant::now(),
        checks: 0,
    };
    let regs = [
        ("ebp", f.ebp),
        ("ebx", f.ebx),
        ("esi", f.esi),
        ("edi", f.edi),
    ];
    for (name, v) in regs {
        search.inspect(name, &[v], 0, false, false);
    }
    let stack = region(f.esp, true)
        .and_then(|info| available(f.esp, &info))
        .unwrap_or(0);
    let mut words = [0u32; 512];
    let n = (stack / 4).min(words.len());
    let ok = n > 0 && copy(f.esp, words.as_mut_ptr().cast(), 4 * n);
    if ok {
        search.inspect("esp", &words[..n], 0, false, false)
    }
    for (name, v) in regs {
        search.follow(name, &[v], 0, false);
    }
    if ok {
        search.follow("esp", &words[..n.min(128)], 0, false);
    }
    search.globals(main);
    log(format_args!(
        "offset_probe_call\tseq={seq}\tcaller={}+0x{:x}\tctx={}\tbuf=0x{:x}\tlen={}\texpected={:?}\ttext={}\theaders={headers:?}\tlimited={}",
        main.name,
        f.caller - main.base,
        diagnostics::field(&payload.key),
        payload.base,
        payload.len,
        search.expected,
        diagnostics::field(&preview),
        search.expired() || search.strong.len() + search.near.len() > 127
    ));
    for row in search.strong.into_iter().chain(search.near).take(127) {
        log(format_args!("offset_probe_hit\tseq={seq}\t{row}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_are_byte_positions_even_for_unaligned_runs() {
        let mut bytes = vec![0; 114];
        for _ in 0..10 {
            bytes.extend_from_slice(&[2, 136, 4, 111, 48, 68, 48]);
        }
        assert_eq!(
            expected(&bytes, &[111, 48, 68, 48]),
            [117, 124, 131, 138, 145, 152, 159, 166]
        );
        assert!(expected(&bytes, &[1, 2, 3]).is_empty());
    }

    #[test]
    fn inaccessible_and_code_addresses_are_rejected() {
        for ptr in [0, 1, u32::MAX, observe as *const () as u32] {
            assert!(region(ptr, false).is_none());
            assert!(source(ptr).is_none());
            assert!(checked(ptr, &mut [0u8; 4], true).is_none());
        }
    }

    #[test]
    fn adjacent_pc_and_length_are_correlated() {
        let payload = Payload {
            base: 0x100000,
            len: 34158,
            key: "test".into(),
            bytes: vec![],
        };
        let mut search = Search {
            payload: &payload,
            expected: vec![117],
            width: 4,
            strong: vec![],
            near: vec![],
            seen: HashSet::new(),
            start: Instant::now(),
            checks: 0,
        };
        let obj = Box::new([payload.len, 114, payload.base + payload.len]);
        search.follow("data", &[obj.as_ptr() as u32], 0x3000, true);
        assert!(
            search
                .strong
                .iter()
                .any(|s| s.contains("data+0x3000->+0x0\tlen=34158\twindow=")
                    && s.contains("pc=+0x4:114/117"))
        );
        assert!(search.strong.iter().any(|s| s.contains("delta=34158")));
        assert!(search.near.iter().any(|s| s.contains("val=114\texp=117")));
    }
}
