//! Only named imports in the ACV, AGS and PGSV call chain are eligible.
pub(crate) mod audio;
#[path = "imports.rs"]
mod imports;
#[path = "offset.rs"]
pub(crate) mod offset;
#[path = "provenance.rs"]
pub(crate) mod provenance;
mod saves;
#[path = "vm.rs"]
pub(crate) mod vm;
use super::*;
use imports::Imports;
use std::{
    cell::RefCell,
    collections::HashMap,
    sync::{
        LazyLock,
        atomic::{AtomicU32, Ordering},
    },
};
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, SetLastError};
use windows_sys::Win32::System::{
    Diagnostics::Debug::ReadProcessMemory,
    ProcessStatus::EnumProcessModules,
    Threading::{
        GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId, GetProcessIdOfThread,
        OpenThread, THREAD_QUERY_LIMITED_INFORMATION,
    },
};
static PATCHES: Mutex<Vec<(usize, usize, usize)>> = Mutex::new(Vec::new());
pub unsafe fn patch(p: *mut usize, value: usize) -> bool {
    unsafe {
        let mut list = PATCHES.lock().unwrap();
        let old = *p;
        if old == value || !replace(p, value) {
            return false;
        }
        list.push((p as usize, old, value));
        true
    }
}
pub fn restore() {
    unsafe {
        for (addr, old, new) in PATCHES.lock().unwrap().drain(..).rev() {
            let p = addr as *mut usize;
            if read::<1>(addr as u32) == Some([new as u32]) {
                replace(p, old);
            }
        }
        provenance::clear();
        CELLS.lock().unwrap().clear();
        crate::counters::totals();
        log(format_args!("iat_restored"));
        crate::diagnostics::flush();
    }
}
pub(crate) fn copy(ptr: u32, out: *mut c_void, n: usize) -> bool {
    unsafe {
        ptr >= 65536
            && ReadProcessMemory(GetCurrentProcess(), ptr as _, out, n, std::ptr::null_mut()) != 0
    }
}
pub(crate) fn read<const N: usize>(p: u32) -> Option<[u32; N]> {
    let mut a = [0; N];
    copy(p, a.as_mut_ptr().cast(), N * 4).then_some(a)
}
fn wide(mut ptr: u32, len: u32) -> Option<String> {
    if ptr & 1 != 0 {
        return None;
    }
    let mut buf = [0u16; 2048];
    let mut pos = 0;
    let max = (len as usize).min(buf.len());
    while pos < max {
        let n = (max - pos).min(128).min((4096 - (ptr as usize % 4096)) / 2);
        let part = &mut buf[pos..pos + n];
        if !copy(ptr, part.as_mut_ptr().cast(), 2 * n) {
            return None;
        }
        if let Some(i) = part.iter().position(|x| *x == 0) {
            pos += i;
            break;
        }
        pos += n;
        ptr = ptr.checked_add((2 * n) as u32)?;
    }
    if pos == buf.len() && len > pos as u32 {
        return None;
    }
    String::from_utf16(&buf[..pos])
        .ok()
        .filter(|s| !s.is_empty() && !s.chars().any(|c| c.is_control() && !c.is_whitespace()))
}
fn clean(s: String) -> String {
    if s.contains(":\\") || s.contains(":/") || s.starts_with("\\\\") {
        return s.rsplit(['\\', '/']).next().unwrap_or("").to_owned();
    }
    s.replace(['\t', '\r', '\n'], " ")
}
fn trace(event: &str, n: u32, text: Option<String>, meta: std::fmt::Arguments) {
    static FILES: OnceLock<Option<Mutex<(File, File)>>> = OnceLock::new();
    if LOG.get().is_none() {
        return;
    }
    if text.is_some() && event.contains("TextFull") {
        offset::ui_dump::once();
    }
    let Some(files) = FILES.get_or_init(|| {
        let d = config::get().diag_dir.as_ref()?;
        let f = |name: &str| {
            OpenOptions::new()
                .append(true)
                .create(true)
                .open(d.join(name))
                .ok()
        };
        Some(Mutex::new((f("text_trace.tsv")?, f("captured_text.tsv")?)))
    }) else {
        return;
    };
    let mut files = files.lock().unwrap();
    let tid = unsafe { GetCurrentThreadId() };
    let _ = writeln!(
        files.0,
        "{tid}\t{event}\t{n}\t{meta}\tms={}",
        diagnostics::elapsed()
    );
    if let Some(t) = text {
        let key = if event.contains("TextFull") {
            match text::context(&t) {
                script::Context::Entry(k) => k,
                script::Context::Ambiguous(_) => "ambiguous".to_owned(),
                script::Context::Unknown => "unresolved".to_owned(),
            }
        } else {
            String::new()
        };
        let _ = writeln!(
            files.1,
            "{tid}\t{event}\t{n}\tUTF-16LE\t{}\t{key}",
            clean(t)
        );
    }
}
type Handles = HashMap<(u32, u32), String>;
static CELLS: LazyLock<Mutex<Handles>> = LazyLock::new(Default::default);
thread_local! {static SOURCE:RefCell<Option<String>>=const{RefCell::new(None)};}
pub(crate) fn scoped(name: Option<String>, run: impl FnOnce() -> u32) -> u32 {
    let prev = SOURCE.replace(name);
    let r = run();
    SOURCE.replace(prev);
    r
}
pub fn source() -> Option<String> {
    SOURCE.with_borrow(Clone::clone)
}
fn lookup(ctx: u32, h: u32) -> Option<String> {
    CELLS.lock().unwrap().get(&(ctx, h)).cloned()
}
fn record(ctx: u32, h: u32, path: Option<String>) -> u32 {
    if h != 0 {
        let mut m = CELLS.lock().unwrap();
        m.remove(&(ctx, h));
        if let Some(path) = path {
            m.insert((ctx, h), path);
        }
    }
    h
}
// Each wrapper keeps the exact stdcall stack width. Only install over the
// matching loader-resolved entry, never over another proxy.
macro_rules! hook{
 ($id:ident,$dll:literal,$sym:literal,($($arg:ident),+),$run:ident $([$caller:ident])?,$body:expr)=>{
 mod $id{
 use super::*;
 pub(super) type Call=unsafe extern "system" fn($(hook!(@t $arg)),+)->u32;
 pub(super) static ORIGINAL:OnceLock<Call>=OnceLock::new();
 hook!(@entry ($($arg),+),$run,$body $(,$caller)?);
 pub(super) fn target()->usize{hook!(@target $id)}
 pub(super) unsafe fn bind(data:&Imports){unsafe{
 if let Some(p)=data.slot($dll.as_bytes(),$sym.as_bytes()){
 let dll=GetModuleHandleA(concat!($dll,"\0").as_ptr());
 if dll.is_null(){return}
 let Some(original)=GetProcAddress(dll,concat!($sym,"\0").as_ptr()) else{return};
 if read::<1>(p as u32)!=Some([original as *const () as u32]){return}
 let _=ORIGINAL.set(std::mem::transmute::<unsafe extern "system" fn()->isize,Call>(original));
 if patch(p,target()){log(format_args!("iat\t{}",$sym));}
 }
 }}
 }
 };
 (@entry ($($arg:ident),+),$run:ident,$body:expr)=>{
 pub(super) unsafe extern "system" fn invoke($($arg:u32),+)->u32{
 let $run=||unsafe{ORIGINAL.get().unwrap()($($arg),+)};
 $body
 }
 };
 (@entry ($($arg:ident),+),$run:ident,$body:expr,$caller:ident)=>{
 // Duplicate the x86 return address as argument zero. The stdcall
 // implementation pops the extra word along with the original arguments.
 #[unsafe(naked)]
 pub(super) unsafe extern "system" fn invoke($($arg:u32),+)->u32{
 core::arch::naked_asm!("push dword ptr [esp]", "jmp {}",sym observed)
 }
 unsafe extern "system" fn observed($caller:u32,$($arg:u32),+)->u32{
 let $run=||unsafe{ORIGINAL.get().unwrap()($($arg),+)};
 $body
 }
 };
 (@target sprite4)=>{hook!(@sprite 4)};
 (@target sprite5)=>{hook!(@sprite 4)};
 (@target typed)=>{hook!(@sprite 4)};
 (@target delayed)=>{hook!(@sprite 8)};
 (@target sprite_ex)=>{hook!(@sprite 8)};
 (@target ex4)=>{hook!(@sprite 8)};
 (@target typed4)=>{hook!(@sprite 4)};
 (@target typed_ex4)=>{hook!(@sprite 8)};
 (@target typed_ex5)=>{hook!(@sprite 8)};
 (@target delay5)=>{hook!(@sprite 4)};
 (@target ex_delay5)=>{hook!(@sprite 8)};
 (@target type_delay5)=>{hook!(@sprite 4)};
 (@target $id:ident)=>{invoke as *const () as usize};
 (@sprite $arg:literal)=>{{
 // Only the opt-in IAT target saves a frame. Tail-jump to the same M9
 // wrapper with the original caller, registers, flags and stdcall arguments.
 #[unsafe(naked)]
 unsafe extern "system" fn sampled(){
 core::arch::naked_asm!("pushad","pushfd","lea eax, [esp + 4]","push dword ptr [esp + 36 + {}]", "push eax",
 "call {}", "popfd","popad","jmp {}",const $arg,sym offset::observe,sym invoke)
 }
 if offset::active(){sampled as *const () as usize}else{invoke as *const () as usize}
 }};
 (@t $arg:ident)=>{u32};
}
hook!(
    cell,
    "PgsvTd.dll",
    "_PGSVTD_TCellFileRead@12",
    (a, b, c),
    run,
    {
        let name = wide(b, 512);
        record(a, scoped(name.clone(), run), name)
    }
);
hook!(
    agf,
    "PgsvTd.dll",
    "_PGSVTD_TCellFileReadAgf@16",
    (a, b, c, d),
    run,
    {
        let name = wide(b, 512);
        record(a, scoped(name.clone(), run), name)
    }
);
hook!(
    synthesis,
    "PgsvTd.dll",
    "_PGSVTD_TCellCnvtReferenceSynthesis@16",
    (a, b, c, d),
    run,
    {
        let name = lookup(a, b);
        record(a, scoped(name.clone(), run), name)
    }
);
hook!(
    delete,
    "PgsvTd.dll",
    "_PGSVTD_TCellDelete@8",
    (a, b),
    run,
    {
        CELLS.lock().unwrap().remove(&(a, b));
        run()
    }
);
hook!(
    layer,
    "PgsvTd.dll",
    "_PGSVTDL_CreateFileRead@12",
    (a, b, c),
    run,
    scoped(wide(c, 512), run)
);
hook!(
    layer_cell,
    "PgsvTd.dll",
    "_PGSVTDL_CreateTCell@16",
    (a, b, c, d),
    run,
    scoped(lookup(a, c), run)
);
hook!(
    texture,
    "PgsvTd.dll",
    "_PGSVTD_TextureCreate@12",
    (a, b, c),
    run,
    scoped(lookup(a, b), run)
);
hook!(
    position,
    "PgsvTd.dll",
    "_PGSVTD_TextureCreatePos@20",
    (a, b, c, d, e),
    run,
    scoped(lookup(a, b), run)
);
hook!(
    upload,
    "pgsv.dll",
    "_PGSV_CreateCellTexture@16",
    (a, b, c, d),
    run,
    {
        if let Some([w, h, _, _]) = read(c) {
            crate::com::texture::scope(w, h, run)
        } else {
            run()
        }
    }
);
macro_rules! sample_ptr {
    ($sym:literal,$ptr:ident,$caller:ident) => {{
        static SAMPLES: provenance::Samples = provenance::Samples::new();
        SAMPLES.observe($sym, $ptr, $caller);
    }};
}
macro_rules! observe_source {
    ($id:ident,$dll:literal,$sym:literal,($($a:ident),+),$src:ident)=>{
        hook!($id,$dll,$sym,($($a),+),run[caller],{
            sample_ptr!($sym,$src,caller);
            run()
        });
    }
}
observe_source!(copy4, "Aoi4.dll", "_AoiStringwCpy@8", (dst, src), src);
observe_source!(copy5, "Aoi5.dll", "_AoiStringwCpy@8", (dst, src), src);
thread_local! {
 static IN_TEXT: std::cell::Cell<bool> = const {std::cell::Cell::new(false)};
}
macro_rules! sprite {
 ($id:ident,$dll:literal,$sym:literal,($($a:ident),+),$src:ident)=>{
 hook!($id,$dll,$sym,($($a),+),run[caller],{
 sample_ptr!($sym,$src,caller);
 if LOG.get().is_some(){
 static COUNT:AtomicU32=AtomicU32::new(0);
 let n=COUNT.fetch_add(1,Ordering::Relaxed)+1;
 if n<=32768||n.is_power_of_two(){trace($sym,n,wide($src,u32::MAX),format_args!("sprite"));}
 }
 vm::scope(caller,run)
 });
 };
}
sprite!(
    sprite4,
    "Ags4.dll",
    "_AgsSpriteCreateText@24",
    (a, b, c, d, e, f),
    a
);
sprite!(
    sprite5,
    "Ags5.dll",
    "_AgsSpriteCreateText@20",
    (a, b, c, d, e),
    a
);
sprite!(
    typed,
    "Ags5.dll",
    "_AgsSpriteCreateTextType@24",
    (a, b, c, d, e, f),
    a
);
sprite!(
    delayed,
    "Ags5.dll",
    "_AgsSpriteCreateTextTypeExDelay@32",
    (a, b, c, d, e, f, g, h),
    b
);
sprite!(
    sprite_ex,
    "Ags5.dll",
    "_AgsSpriteCreateTextEx@24",
    (a, b, c, d, e, f),
    b
);
sprite!(
    ex4,
    "Ags4.dll",
    "_AgsSpriteCreateTextEx@28",
    (a, b, c, d, e, f, g),
    b
);
sprite!(
    typed4,
    "Ags4.dll",
    "_AgsSpriteCreateTextType@28",
    (a, b, c, d, e, f, g),
    a
);
sprite!(
    typed_ex4,
    "Ags4.dll",
    "_AgsSpriteCreateTextTypeEx@32",
    (a, b, c, d, e, f, g, h),
    b
);
sprite!(
    typed_ex5,
    "Ags5.dll",
    "_AgsSpriteCreateTextTypeEx@28",
    (a, b, c, d, e, f, g),
    b
);
sprite!(
    delay5,
    "Ags5.dll",
    "_AgsSpriteCreateTextDelay@24",
    (a, b, c, d, e, f),
    a
);
sprite!(
    ex_delay5,
    "Ags5.dll",
    "_AgsSpriteCreateTextExDelay@28",
    (a, b, c, d, e, f, g),
    b
);
sprite!(
    type_delay5,
    "Ags5.dll",
    "_AgsSpriteCreateTextTypeDelay@28",
    (a, b, c, d, e, f, g),
    a
);
fn track_open(h: u32, path: u32, mode: u32, ansi: bool) -> u32 {
    let err = unsafe { GetLastError() };
    if h != u32::MAX {
        script::close(h);
        if mode == 3
            && if ansi {
                script::file_path(h).is_some_and(|p| {
                    p.file_name()
                        .is_some_and(|n| n.eq_ignore_ascii_case("box.vfs"))
                })
            } else {
                wide(path, 1024).is_some_and(|p| {
                    p.rsplit(['/', '\\'])
                        .next()
                        .is_some_and(|s| s.eq_ignore_ascii_case("box.vfs"))
                })
            }
        {
            script::archive(h);
        }
    }
    unsafe { SetLastError(err) };
    h
}
hook!(
    file_create,
    "KERNEL32.dll",
    "CreateFileW",
    (path, access, share, security, mode, flags, template),
    run,
    track_open(run(), path, mode, false)
);
hook!(
    file_create_a,
    "KERNEL32.dll",
    "CreateFileA",
    (path, access, share, security, mode, flags, template),
    run,
    track_open(run(), path, mode, true)
);
// Select the read path at IAT installation. The default instantiation has
// no runtime environment check, snapshot, or offset state.
macro_rules! read_hook {
    ($id:ident, $sample:literal) => {
        hook!(
            $id,
            "KERNEL32.dll",
            "ReadFile",
            (h, buf, n, bytes, overlap),
            run[caller],
            {
                let ok = run();
                let err = unsafe { GetLastError() };
                if script::tracked(h) {
                    if overlap != 0 {
                        // Pending operations have no reliable completion count here.
                        static N: AtomicU32 = AtomicU32::new(0);
                        if N.fetch_add(1, Ordering::Relaxed) < 8 {
                            log(format_args!(
                                "box_read_overlapped\th={h:x}\tok={ok}\terr={err}"
                            ));
                        }
                    } else if ok != 0
                        && let Some([actual]) = read(bytes)
                    {
                        script::read::<$sample>(h, actual, buf, caller)
                    }
                }
                unsafe { SetLastError(err) };
                ok
            }
        );
    };
}
read_hook!(file_read, false);
read_hook!(sampled_read, true);
hook!(
    file_seek,
    "KERNEL32.dll",
    "SetFilePointer",
    (h, delta, high, method),
    run,
    {
        let pos = run();
        let err = unsafe { GetLastError() };
        if pos != u32::MAX {
            script::seek(h, pos)
        }
        unsafe { SetLastError(err) };
        pos
    }
);
// LARGE_INTEGER occupies two consecutive stack words on x86. Ask for the
// effective absolute position even when the caller discarded the result.
hook!(
    file_seek_ex,
    "KERNEL32.dll",
    "SetFilePointerEx",
    (h, low, high, out, method),
    run,
    {
        if !script::tracked(h) {
            return run();
        }
        let mut position = 0i64;
        let result = if out == 0 {
            &mut position as *mut _ as u32
        } else {
            out
        };
        let ok = unsafe { ORIGINAL.get().unwrap()(h, low, high, result, method) };
        let err = unsafe { GetLastError() };
        if ok != 0
            && let Some([pos, upper]) = read(result)
        {
            script::seek(h, if upper == 0 { pos } else { u32::MAX });
        }
        unsafe { SetLastError(err) };
        ok
    }
);
hook!(file_close, "KERNEL32.dll", "CloseHandle", (h), run, {
    script::close(h);
    run()
});
fn opened(path: u32, entry: u32, handle: u32) -> u32 {
    let Some(name) = wide(path, 512) else {
        return handle;
    };
    if LOG.get().is_some() {
        static N: AtomicU32 = AtomicU32::new(0);
        trace(
            "_AoiVfsFileOpen@8",
            N.fetch_add(1, Ordering::Relaxed) + 1,
            Some(name.clone()),
            format_args!("handle={handle:x}"),
        );
    }
    if handle != u32::MAX {
        let leaf = name.rsplit(['/', '\\']).next().unwrap_or("").to_lowercase();
        if (hd() || crate::harness::enabled()) && leaf.ends_with(".agf") {
            let qualified = script::file_path(handle).and_then(|p| {
                if !p.extension()?.eq_ignore_ascii_case("vfs") {
                    return None;
                }
                let group = p.file_stem()?.to_str()?;
                Some(format!("{group}/{leaf}"))
            });
            crate::com::texture::requested(qualified.as_deref().unwrap_or(&name));
        }
        if leaf.ends_with(".box") {
            script::open(handle, &leaf, entry.checked_add(10).and_then(read::<2>));
        }
    }
    handle
}
hook!(
    capture_view,
    "pgsv.dll",
    "_PGSV_CaptureViewPort@8",
    (pgsv, index),
    run,
    {
        if index == 0
            && let Some(bitmap) = crate::com::readback::capture()
        {
            return bitmap;
        }
        run()
    }
);
hook!(
    movie,
    "Ags5.dll",
    "_CTaskMoviePlay@24",
    (a, b, c, d, e, f),
    run,
    {
        log(format_args!("movie_task"));
        run()
    }
);
hook!(open4, "Aoi4.dll", "_AoiVfsFileOpen@8", (a, b), run, {
    let h = run();
    let err = unsafe { GetLastError() };
    opened(a, b, h);
    unsafe { SetLastError(err) };
    h
});
hook!(open5, "Aoi5.dll", "_AoiVfsFileOpen@8", (a, b), run, {
    let h = run();
    let err = unsafe { GetLastError() };
    opened(a, b, h);
    unsafe { SetLastError(err) };
    h
});
macro_rules! dialogue {
    ($id:ident,$sym:literal) => {
        hook!(
            $id,
            "PgsvTd.dll",
            $sym,
            (a, b, c, d, e, f, g),
            run[caller],
            {
                sample_ptr!($sym, c, caller);
                static COUNT: AtomicU32 = AtomicU32::new(0);
                if IN_TEXT.replace(true) {
                    return run();
                }
                struct Exit;
                impl Drop for Exit {
                    fn drop(&mut self) {
                        IN_TEXT.set(false)
                    }
                }
                let _exit = Exit;
                let Some(s) = wide(c, u32::MAX) else {
                    return crate::dialogue::scope(false, false, "", run);
                };
                trace(
                    $sym,
                    COUNT.fetch_add(1, Ordering::Relaxed) + 1,
                    Some(s.clone()),
                    format_args!("ctx={a:x}"),
                );
                let p = text::replacement(&s, &text::context(&s)).unwrap_or(c);
                let enabled = hd() || crate::harness::enabled();
                let rendered = if p == c {
                    s
                } else {
                    wide(p, u32::MAX).unwrap_or_default()
                };
                crate::harness::text_scope(&rendered, || {
                    crate::dialogue::scope(enabled, stringify!($id) == "piece", &rendered, || {
                        if p == c {
                            run()
                        } else {
                            unsafe { ORIGINAL.get().unwrap()(a, b, p, d, e, f, g) }
                        }
                    })
                })
            }
        );
    };
}
dialogue!(full, "_PGSVTDL_CreateTextFull@28");
dialogue!(piece, "_PGSVTDL_CreatePieceTextFull@28");
hook!(
    font,
    "PgsvTd.dll",
    "_PGSVTD_SysTextFontSet@16",
    (a, b, c, d),
    run,
    {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let face = text::face().filter(|_| c != 0);
        trace(
            "_PGSVTD_SysTextFontSet@16",
            COUNT.fetch_add(1, Ordering::Relaxed) + 1,
            wide(face.unwrap_or(c), 32),
            format_args!("ctx={a:x}\tindex={b}"),
        );
        if let Some(p) = face {
            unsafe { ORIGINAL.get().unwrap()(a, b, p, d) }
        } else {
            run()
        }
    }
);
hook!(
    create,
    "GDI32.dll",
    "CreateFontW",
    (a, b, c, d, e, f, g, h, i, j, k, l, m, n),
    run,
    {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let face = text::face();
        let (width, charset, quality, name) = text::font_args(face, b, i, l, n);
        if LOG.get().is_some() {
            trace(
                "CreateFontW",
                COUNT.fetch_add(1, Ordering::Relaxed) + 1,
                wide(name, 32),
                format_args!(
                    "height={}\twidth={width}\tweight={e}\tcharset={charset}\tquality={quality}",
                    a as i32
                ),
            )
        }
        let h = if face.is_some() {
            unsafe {
                ORIGINAL.get().unwrap()(a, width, c, d, e, f, g, h, charset, j, k, quality, m, name)
            }
        } else {
            run()
        };
        if h != 0 {
            crate::dialogue::font(h)
        }
        h
    }
);
hook!(color, "GDI32.dll", "SetTextColor", (dc, rgb), run, {
    let old = run();
    if old != u32::MAX {
        crate::dialogue::color(dc, rgb)
    }
    old
});
hook!(width5, "Aoi5.dll", "_AoiStrw2ByteIs@4", (a), run, {
    crate::dialogue::hint(a);
    run()
});
hook!(
    widen5,
    "Aoi5.dll",
    "_AoiStrw1to2Byte@8",
    (out, code),
    run,
    {
        let changed = run();
        if changed != 0 && crate::dialogue::piece_mode() {
            let mut wide = 0u16;
            if copy(out, std::ptr::addr_of_mut!(wide).cast(), 2) {
                crate::dialogue::widened(code, wide);
            }
        }
        changed
    }
);
hook!(
    draw,
    "USER32.dll",
    "DrawTextExW",
    (a, b, c, d, e, f),
    run,
    {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let result = run();
        if result != 0
            && e & 0x400 == 0
            && crate::dialogue::active()
            && let Some(text) = wide(b, c)
            && let Some(rect) = read::<4>(d)
        {
            crate::dialogue::draw(&text, a, rect);
        }
        let n = COUNT.fetch_add(1, Ordering::Relaxed) + 1;
        if LOG.get().is_some() && (n <= 32768 || n.is_power_of_two()) {
            trace(
                "DrawTextExW",
                n,
                wide(b, c),
                format_args!("length={}\tformat={e:x}", c as i32),
            )
        }
        result
    }
);
hook!(
    glyph,
    "GDI32.dll",
    "GetGlyphOutlineW",
    (a, b, c, d, e, f, g),
    run,
    {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        if c == 5 && f != 0 {
            crate::dialogue::outline(b, a)
        }
        let n = COUNT.fetch_add(1, Ordering::Relaxed) + 1;
        if LOG.get().is_some() && (n <= 32768 || n.is_power_of_two()) {
            trace(
                "GetGlyphOutlineW",
                n,
                None,
                format_args!("glyph={b:x}\tformat={c:x}"),
            )
        }
        run()
    }
);
fn local_thread(tid: u32) -> bool {
    if tid == 0 {
        return false;
    }
    unsafe {
        if tid == GetCurrentThreadId() {
            return true;
        }
        let h = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, tid);
        if h.is_null() {
            return false;
        }
        let same = GetProcessIdOfThread(h) == GetCurrentProcessId();
        CloseHandle(h);
        same
    }
}
fn strip_hook_module(id: u32, tid: u32) -> bool {
    const WH_KEYBOARD_LL: u32 = 13;
    const WH_MOUSE_LL: u32 = 14;
    local_thread(tid) || (tid == 0 && matches!(id, WH_KEYBOARD_LL | WH_MOUSE_LL))
}
// In-process thread hooks and low-level input hooks execute in the installing
// process without DLL injection; passing a null module handle avoids Windows'
// fixed session-wide hook module table limit.
hook!(
    pgsv_hook,
    "USER32.dll",
    "SetWindowsHookExW",
    (id, lpfn, hmod, tid),
    run,
    {
        if hmod != 0 && strip_hook_module(id, tid) {
            unsafe { ORIGINAL.get().unwrap()(id, lpfn, 0, tid) }
        } else {
            run()
        }
    }
);
fn dinput8_hook_blocked() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, SetWindowsHookExW, UnhookWindowsHookEx,
    };
    unsafe extern "system" fn probe(code: i32, wp: usize, lp: isize) -> isize {
        unsafe { CallNextHookEx(std::ptr::null_mut(), code, wp, lp) }
    }
    unsafe {
        let dinput = GetModuleHandleW(windows_sys::w!("dinput8.dll"));
        if dinput.is_null() {
            return false;
        }
        SetLastError(0);
        let hook = SetWindowsHookExW(14, Some(probe), dinput, 0);
        if !hook.is_null() {
            UnhookWindowsHookEx(hook);
            return false;
        }
        let err = GetLastError();
        log(format_args!("dinput8_ll_hook_blocked\terr={err}"));
        err == 126
    }
}
unsafe fn input(data: &Imports) {
    unsafe {
        if (crate::harness::enabled() || com::input::fallback_active())
            && let Some(slot) = data.slot(b"DINPUT8.dll", b"DirectInput8Create")
        {
            com::input::install(slot);
        }
        let mut pairs: Vec<(&str, usize)> = vec![
            ("GetCursorPos", window::cursor as *const () as usize),
            ("SetCursorPos", window::warp as *const () as usize),
            ("GetClientRect", window::logical as *const () as usize),
        ];
        if crate::harness::active() {
            pairs.extend([
                (
                    "GetAsyncKeyState",
                    window::async_key_state as *const () as usize,
                ),
                ("GetKeyState", window::key_state as *const () as usize),
                (
                    "GetForegroundWindow",
                    window::foreground_window as *const () as usize,
                ),
                (
                    "GetActiveWindow",
                    window::active_window as *const () as usize,
                ),
                ("GetFocus", window::focus_window as *const () as usize),
            ]);
            if crate::harness::headless() {
                pairs.extend([
                    ("ShowWindow", window::show_window as *const () as usize),
                    (
                        "SetForegroundWindow",
                        window::request_foreground as *const () as usize,
                    ),
                    (
                        "SetActiveWindow",
                        window::request_focus as *const () as usize,
                    ),
                    ("SetFocus", window::request_focus as *const () as usize),
                    ("MessageBoxA", window::message_box_a as *const () as usize),
                    ("MessageBoxW", window::message_box_w as *const () as usize),
                ]);
            }
        }
        for (name, value) in pairs {
            if let Some(p) = data.slot(b"USER32.dll", name.as_bytes())
                && GetProcAddress(
                    GetModuleHandleA(c"user32.dll".as_ptr().cast()),
                    CString::new(name).unwrap().as_ptr().cast(),
                )
                .is_some_and(|f| f as usize == *p)
            {
                patch(p, value);
            }
        }
    }
}
fn modules() -> Vec<*mut c_void> {
    let mut modules = vec![std::ptr::null_mut(); 128];
    loop {
        let mut needed = 0;
        let bytes = std::mem::size_of_val(modules.as_slice()) as u32;
        if unsafe {
            EnumProcessModules(
                GetCurrentProcess(),
                modules.as_mut_ptr(),
                bytes,
                &mut needed,
            )
        } == 0
        {
            return vec![];
        }
        modules.resize(
            needed as usize / size_of::<*mut c_void>(),
            std::ptr::null_mut(),
        );
        if needed <= bytes {
            return modules;
        }
    }
}
fn same_directory(a: Option<&std::path::Path>, b: Option<&std::path::Path>) -> bool {
    match (
        a.and_then(std::path::Path::parent),
        b.and_then(std::path::Path::parent),
    ) {
        (Some(a), Some(b)) => a.as_os_str().eq_ignore_ascii_case(b.as_os_str()),
        _ => false,
    }
}
fn module_path(m: *mut c_void) -> Option<PathBuf> {
    let mut buf = vec![0; 32768];
    let n = unsafe { GetModuleFileNameW(m, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n == 0 || n >= buf.len() {
        return None;
    }
    Some(PathBuf::from(OsString::from_wide(&buf[..n])))
}
pub(crate) unsafe fn install_saves(proxy: *mut c_void, backup: *mut c_void) -> bool {
    let config = config::get();
    let Some(root) = config.save_dir.as_deref() else {
        return false;
    };
    if !root.is_absolute() || !root.is_dir() || root == config.game_dir {
        return false;
    }
    let all = modules();
    let main = unsafe { GetModuleHandleW(std::ptr::null()) };
    if !all.contains(&main) || !all.contains(&backup) {
        return false;
    }
    let mut installed = 0;
    for m in all {
        if m == proxy || m.is_null() {
            continue;
        }
        let path = module_path(m);
        let sibling = path.as_ref().and_then(|p| p.parent()).is_some_and(|p| {
            p.as_os_str()
                .eq_ignore_ascii_case(config.game_dir.as_os_str())
        });
        let Some(data) = Imports::loaded(m) else {
            if m == main || m == backup {
                return false;
            }
            continue;
        };
        if m != main && m != backup && !sibling && !data.engine() {
            continue;
        }
        let Some(count) = (unsafe { saves::bind(&data) }) else {
            return false;
        };
        installed += count;
    }
    log(format_args!(
        "modern-aoi/acv/save-redirection/v1\tinstalled={installed}"
    ));
    installed > 0
}

unsafe fn bind_files(data: &Imports) {
    for bind in [
        file_create::bind as unsafe fn(&Imports),
        file_create_a::bind,
        if offset::active() {
            sampled_read::bind
        } else {
            file_read::bind
        },
        file_seek::bind,
        file_seek_ex::bind,
        file_close::bind,
    ] {
        unsafe { bind(data) }
    }
}
pub unsafe fn install(proxy: *mut c_void, acv: *mut c_void) {
    unsafe {
        if !crate::harness::enabled() && dinput8_hook_blocked() {
            com::input::enable_fallback();
            log(format_args!("dinput8_win32_fallback\tenabled=true"));
        }
        if (hd() || crate::harness::active())
            && let Some(data) = Imports::loaded(acv)
        {
            input(&data)
        }
        let dinput = GetModuleHandleW(windows_sys::w!("dinput8.dll"));
        if !dinput.is_null()
            && let Some(data) = Imports::loaded(dinput)
        {
            pgsv_hook::bind(&data);
        }
        let backup = module_path(acv);
        let main = GetModuleHandleW(std::ptr::null());
        offset::init(main);
        let system = module_path(GetModuleHandleW(windows_sys::w!("kernel32.dll")));
        for m in std::iter::once(main).chain(modules().into_iter().filter(|&m| m != main)) {
            if m.is_null() || m == proxy || m == acv {
                continue;
            }
            let path = module_path(m);
            let sibling = same_directory(path.as_deref(), backup.as_deref());
            if m != main && same_directory(path.as_deref(), system.as_deref()) {
                continue;
            }
            let leaf = path
                .as_deref()
                .and_then(std::path::Path::file_name)
                .and_then(|p| p.to_str())
                .unwrap_or("<unnamed>");
            let name = leaf.to_ascii_lowercase();
            if matches!(name.as_str(), "acv_d3d92.dll" | "acv_d3d92_backup.dll") {
                continue;
            }
            let Some(data) = Imports::loaded(m) else {
                if m == main {
                    log(format_args!("file_main\t{leaf}\timports_unavailable"))
                }
                continue;
            };
            if m != main && !sibling && !data.engine() {
                continue;
            }
            log(format_args!("file_module\t{leaf}\tmain={}", m == main));
            bind_files(&data);
            if crate::harness::active() && (m == main || sibling) {
                input(&data);
            }
            if provenance::enabled() {
                copy4::bind(&data);
                copy5::bind(&data);
            }
            if m != main
                && !(sibling
                    && (data.engine() || matches!(name.as_str(), "pgsvtd.dll" | "pgsv.dll")))
            {
                continue;
            }
            for bind in [
                sprite4::bind,
                sprite5::bind,
                typed::bind,
                delayed::bind,
                sprite_ex::bind,
                ex4::bind,
                typed4::bind,
                typed_ex4::bind,
                typed_ex5::bind,
                delay5::bind,
                ex_delay5::bind,
                type_delay5::bind,
            ] {
                bind(&data)
            }
            if name == "pgsv.dll" {
                pgsv_hook::bind(&data);
            }
            if name == "pgsvtd.dll" {
                create::bind(&data);
                if hd() || crate::harness::enabled() {
                    width5::bind(&data);
                    widen5::bind(&data);
                }
                if hd() || crate::harness::enabled() || LOG.get().is_some() {
                    color::bind(&data);
                    draw::bind(&data);
                    glyph::bind(&data);
                }
            }
            for bind in [full::bind, piece::bind, font::bind] {
                bind(&data)
            }
            movie::bind(&data);
            open4::bind(&data);
            open5::bind(&data);
            if hd() || crate::harness::enabled() {
                if name.starts_with("ags") {
                    if hd() {
                        capture_view::bind(&data);
                        if capture_view::ORIGINAL.get().is_some() {
                            crate::com::readback::ENABLED.store(true, Ordering::Relaxed);
                        }
                    }
                    input(&data)
                }
                for bind in [
                    cell::bind,
                    agf::bind,
                    layer::bind,
                    layer_cell::bind,
                    texture::bind,
                    position::bind,
                    synthesis::bind,
                    delete::bind,
                    upload::bind,
                ] {
                    bind(&data)
                }
            }
        }
    }
}
#[test]
fn bounded_reads_and_restore() {
    unsafe {
        let words = [0x3042u16, 0x3044, 0];
        assert_eq!(wide(words.as_ptr() as u32, 1).as_deref(), Some("\u{3042}"));
        assert!(wide(1, 20).is_none());
        let mut table = Box::new([1usize, 2, 3]);
        for x in table.iter_mut() {
            assert!(patch(x, 42))
        }
        restore();
        assert_eq!(*table, [1, 2, 3]);
        assert!(local_thread(GetCurrentThreadId()));
        assert!(!local_thread(0));
        assert!(strip_hook_module(4, GetCurrentThreadId()));
        assert!(strip_hook_module(13, 0));
        assert!(strip_hook_module(14, 0));
        assert!(!strip_hook_module(4, 0));
        assert!(!strip_hook_module(2, 0));
    }
}

#[cfg(test)]
#[path = "text_fixture.rs"]
mod text_fixture;
