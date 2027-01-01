//! The live VM reports the end PC for the entire message, including its terminator.
use super::*;
use aoi_assets::profile::ScriptVm;
use std::cell::Cell;

struct Verified {
    layout: ScriptVm,
    base: u32,
    name: String,
}
static VM: OnceLock<Verified> = OnceLock::new();

pub(super) fn init(
    layout: ScriptVm,
    base: u32,
    name: String,
    stamp: u32,
    size: u32,
    data: &[(u32, u32)],
) {
    if layout.main_timestamp == stamp
        && layout.main_size_of_image == size
        && data
            .iter()
            .any(|&(r, n)| layout.vm_ptr_rva >= r && layout.vm_ptr_rva + 4 <= r + n)
    {
        let _ = VM.set(Verified { layout, base, name });
    } else {
        log(format_args!("script_vm\timage_mismatch"));
    }
}
pub(super) fn enabled() -> bool {
    VM.get().is_some()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Route {
    Entry,
    Dialogue(u32),
    Replay,
    Ui,
}
thread_local! {
    static ACTIVE:Cell<Option<(u32,u32)>>=const{Cell::new(None)};
    static CALL:Cell<(Route,Option<u32>)>=const{Cell::new((Route::Entry,None))};
}
pub(crate) fn read_span(base: u32, len: u32, entry: bool) {
    if !enabled() {
        return;
    }
    if entry
        || ACTIVE
            .get()
            .is_some_and(|(p, n)| base < p.saturating_add(n) && p < base.saturating_add(len))
    {
        ACTIVE.set(entry.then_some((base, len)));
    }
}
pub(crate) fn route() -> Route {
    CALL.get().0
}
pub(crate) fn caller() -> Option<String> {
    Some(format!("{}+0x{:x}", VM.get()?.name, CALL.get().1?))
}
fn word(p: u32) -> Option<u32> {
    let mut bytes = [0; 4];
    offset::checked(p, &mut bytes, true)?;
    Some(u32::from_le_bytes(bytes))
}

// Keep diagnosis independent of the timed correlation scan and of routing.
fn slots(
    v: ScriptVm,
    base: u32,
    data: &[(u32, u32)],
    (buf, len): (u32, u32),
    hits: &mut Vec<(u32, bool)>,
    mut emit: impl FnMut(String),
) {
    let mut block = [0u32; 1024];
    for &(rva, size) in data {
        offset::visit(base, rva, size, true, |start, n| {
            let end = start + n;
            let mut pos = start.next_multiple_of(4);
            while pos < end && hits.len() < 16 {
                let count = block.len().min(((end - pos) / 4) as usize);
                if count == 0 || !copy(base + pos, block.as_mut_ptr().cast(), count * 4) {
                    break;
                }
                for (i, &obj) in block[..count].iter().enumerate() {
                    if hits.len() == 16 {
                        return;
                    }
                    let r = pos + 4 * i as u32;
                    if obj < 65536 || hits.contains(&(r, obj == buf)) {
                        continue;
                    }
                    if obj == buf {
                        if (4..=32)
                            .step_by(4)
                            .any(|d| d + 4 <= rva + size - r && word(base + r + d) == Some(len))
                        {
                            hits.push((r, true));
                            emit(format!(
                                "kind=direct\trva=0x{r:x}\tbuf=0x{buf:x}\tlen={len}"
                            ));
                        }
                    } else if obj.is_multiple_of(4)
                        && offset::heap(obj)
                        && obj.checked_add(v.buf_offset).and_then(word) == Some(buf)
                        && obj.checked_add(v.len_offset).and_then(word) == Some(len)
                        && let Some(pc) = obj.checked_add(v.pc_offset).and_then(word)
                    {
                        hits.push((r, false));
                        emit(format!("kind=ptr\trva=0x{r:x}\tobj=0x{obj:x}\tpc={pc}"));
                    }
                }
                pos += 4 * count as u32;
            }
        });
    }
}
fn classify(v: ScriptVm, base: u32, rva: u32, active: Option<(u32, u32)>) -> Route {
    if rva == v.log_caller_rva {
        return Route::Replay;
    }
    if rva != v.dialogue_caller_rva {
        return Route::Ui;
    }
    let slot = base.checked_add(v.vm_ptr_rva).and_then(word);
    let obj = match v.active_vm_offset {
        Some(offset) => slot
            .filter(|p| *p >= 65536 && p.is_multiple_of(4))
            .and_then(|p| p.checked_add(offset))
            .and_then(word),
        None => slot,
    };
    let field = |offset| {
        obj.filter(|p| *p >= 65536 && p.is_multiple_of(4))?
            .checked_add(offset)
            .and_then(word)
    };
    let (buf, len, pc) = (field(v.buf_offset), field(v.len_offset), field(v.pc_offset));
    let reason = match active {
        None => "no_active_read",
        Some((p, n)) if p < 65536 || p.checked_add(n).is_none() => "invalid_span",
        _ if obj.is_none() => "slot_unreadable",
        _ if buf.is_none() || len.is_none() || pc.is_none() => "object_unreadable",
        Some((p, _)) if Some(p) != buf => "buffer_mismatch",
        Some((_, n)) if Some(n) != len => "length_mismatch",
        Some((_, n)) => match pc {
            Some(value) if (1..=n).contains(&value) => return Route::Dialogue(value),
            _ => "pc_range",
        },
    };
    if let Some(logger) = LOG.get() {
        let ctx = match script::current() {
            script::Context::Entry(k) => diagnostics::field(&k),
            script::Context::Unknown => "unknown".into(),
            script::Context::Ambiguous(_) => "ambiguous".into(),
        };
        let addr = |p: Option<u32>| p.map_or_else(|| "none".to_owned(), |p| format!("0x{p:x}"));
        let number = |n: Option<u32>| n.map_or_else(|| "none".to_owned(), |n| n.to_string());
        let span = active.map_or_else(|| "none".to_owned(), |(p, n)| format!("(0x{p:x},{n})"));
        let key = format!(
            "vm_miss\tctx={ctx}\treason={reason}\tactive={span}\tobj={}\tobj_buf={}\tobj_len={}",
            addr(obj),
            addr(buf),
            number(len)
        );
        // A changing PC alone must not turn a persistent mismatch into one row per line.
        logger.once_with(key, |key| format!("{key}\tobj_pc={}", number(pc)));
        if let Some(span) = active
            && let Some((image, data)) = offset::data()
            && image == base
        {
            type HitsByContext = HashMap<String, Vec<(u32, bool)>>;
            static HITS: LazyLock<Mutex<HitsByContext>> = LazyLock::new(Default::default);
            let mut all = HITS.lock().unwrap();
            let hits = all.entry(ctx.clone()).or_default();
            slots(v, base, data, span, hits, |row| {
                log(format_args!("vm_slot_hit\tctx={ctx}\t{row}"))
            });
        }
    }
    Route::Entry
}
fn scoped<T>(route: Route, rva: u32, run: impl FnOnce() -> T) -> T {
    struct Restore((Route, Option<u32>));
    impl Drop for Restore {
        fn drop(&mut self) {
            CALL.set(self.0)
        }
    }
    let _guard = Restore(CALL.replace((route, Some(rva))));
    run()
}
pub(super) fn scope(caller: u32, run: impl FnOnce() -> u32) -> u32 {
    let Some(vm) = VM.get() else { return run() };
    let rva = caller.wrapping_sub(vm.base);
    if rva >= vm.layout.main_size_of_image {
        return run();
    }
    let err = unsafe { GetLastError() };
    let route = classify(vm.layout, vm.base, rva, ACTIVE.get());
    unsafe { SetLastError(err) }
    scoped(route, rva, run)
}

#[test]
fn null_primary_and_adjacent_prologue_slot() {
    let v = ScriptVm::decode("557124c3:cc000:d334:150e:7f818:34:44:40").unwrap();
    let mut obj = Box::new([0u32; 18]);
    obj[13] = 0x6b94788;
    obj[17] = 34158;
    obj[16] = 132;
    let mut words = [0u32; 24];
    words[1] = obj.as_ptr() as u32;
    words[2] = obj[13];
    words[10] = obj[17];
    let p = words.as_ptr() as u32;
    let mut info = MEMORY_BASIC_INFORMATION::default();
    unsafe {
        VirtualQuery(p as _, &mut info, size_of_val(&info));
    }
    let base = info.AllocationBase as u32;
    let rva = p - base;
    let mut hits = vec![];
    let mut rows = vec![];
    let mut scan = |n| {
        slots(
            v,
            base,
            &[(rva, size_of_val(&words) as u32)],
            (obj[13], n),
            &mut hits,
            |row| rows.push(row),
        )
    };
    scan(34157);
    scan(34158);
    scan(34158);
    assert_eq!(
        rows,
        [
            format!(
                "kind=ptr\trva=0x{:x}\tobj=0x{:x}\tpc=132",
                rva + 4,
                words[1]
            ),
            format!("kind=direct\trva=0x{:x}\tbuf=0x6b94788\tlen=34158", rva + 8)
        ]
    );
    words.fill(obj.as_ptr() as u32);
    std::hint::black_box(&words);
    slots(
        v,
        base,
        &[(rva, size_of_val(&words) as u32)],
        (obj[13], obj[17]),
        &mut hits,
        |row| rows.push(row),
    );
    assert_eq!(rows.len(), 16);
    std::hint::black_box((obj, words));
}

#[test]
pub(super) fn checked_end_pc_and_nested_routes() {
    let v = ScriptVm::decode("557124c3:cc000:d334:150e:7f818:34:44:40").unwrap();
    let mut obj = [0u32; 18];
    obj[13] = 0x123400;
    obj[16] = 500;
    obj[17] = 500;
    let slot = obj.as_mut_ptr() as u32;
    let base = (&slot as *const u32 as u32).wrapping_sub(v.vm_ptr_rva);
    let get = |span| classify(v, base, v.dialogue_caller_rva, Some(span));
    assert_eq!(get((0x123400, 500)), Route::Dialogue(500));
    assert_eq!(get((0x123404, 500)), Route::Entry);
    assert_eq!(get((0x123400, 501)), Route::Entry);
    let manager = [0u32, slot];
    let root = manager.as_ptr() as u32;
    let nested = ScriptVm {
        active_vm_offset: Some(4),
        ..v
    };
    let nested_base = (&root as *const u32 as u32).wrapping_sub(v.vm_ptr_rva);
    let current = |n| {
        classify(
            nested,
            nested_base,
            v.dialogue_caller_rva,
            Some((0x123400, n)),
        )
    };
    assert_eq!(current(500), Route::Dialogue(500));
    assert_eq!(current(501), Route::Entry);
    for pc in [0, 501] {
        obj[16] = pc;
        std::hint::black_box(&obj);
        assert_eq!(get((0x123400, 500)), Route::Entry);
        assert_eq!(get((0x123400, 501)), Route::Entry);
    }
    assert_eq!(classify(v, base, v.log_caller_rva, None), Route::Replay);
    assert_eq!(classify(v, base, 0x52399, None), Route::Ui);
    scoped(Route::Dialogue(100), v.dialogue_caller_rva, || {
        scoped(Route::Ui, 0x532ba, || assert_eq!(route(), Route::Ui));
        assert_eq!(route(), Route::Dialogue(100));
    });
    assert_eq!(route(), Route::Entry);
}

#[cfg(test)]
pub(crate) fn simulate<T>(route: Route, run: impl FnOnce() -> T) -> T {
    scoped(route, 0, run)
}
