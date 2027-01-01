#![cfg(all(windows, target_arch = "x86"))]
use std::{
    fs::{File, OpenOptions},
    io::Write,
    sync::{
        OnceLock,
        atomic::{AtomicU32, Ordering},
    },
};

// Force a normal loader dependency even if only intercepted functions are used.
#[link(name = "adm_backup", kind = "raw-dylib")]
unsafe extern "system" {
    #[link_ordinal(23)]
    fn get_dc(screen: usize) -> usize;
    #[link_ordinal(27)]
    fn create_cell(cell: usize, w: u32, h: u32) -> i32;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn OutputDebugStringA(message: *const u8);
}
static DC: AtomicU32 = AtomicU32::new(0);
static CELL: AtomicU32 = AtomicU32::new(0);

// Opt in by pre-creating a log beside the game executable. Open it only
// on the first intercepted call, outside loader initialization.
fn trace(args: std::fmt::Arguments<'_>) {
    static LOG: OnceLock<Option<File>> = OnceLock::new();
    if let Some(mut file) = LOG
        .get_or_init(|| {
            let exe = std::env::current_exe().ok()?;
            let mut file = OpenOptions::new()
                .append(true)
                .open(exe.with_file_name("adm41_trace.log"))
                .ok()?;
            let _ = writeln!(file, "pid={} exe={}", std::process::id(), exe.display());
            Some(file)
        })
        .as_ref()
    {
        let _ = writeln!(file, "{args}");
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn trace_dc(screen: usize) -> usize {
    crate::diag::count("trace_dc_calls");
    let n = DC.fetch_add(1, Ordering::Relaxed) + 1;
    trace(format_args!("GetDC #{n}"));
    unsafe {
        OutputDebugStringA(c"adm41 GetDC\n".as_ptr().cast());
        get_dc(screen)
    }
}
// Duplicate the return address as a fourth stdcall argument. The callee
// pops the extra word along with the three original arguments.
#[unsafe(naked)]
#[unsafe(no_mangle)]
pub extern "system" fn trace_cell(_cell: usize, _w: u32, _h: u32) -> i32 {
    core::arch::naked_asm!("push dword ptr [esp]","jmp {}",sym cell_call)
}
extern "system" fn cell_call(caller: usize, cell: usize, w: u32, h: u32) -> i32 {
    crate::diag::count("trace_cell_calls");
    let n = CELL.fetch_add(1, Ordering::Relaxed) + 1;
    trace(format_args!("CreateCell #{n} {w}x{h}"));
    unsafe {
        OutputDebugStringA(c"adm41 CreateCell\n".as_ptr().cast());
        let result = create_cell(cell, w, h);
        if result != 0
            && cell != 0
            && let Ok(mut guard) = hooks::MAIN.try_lock()
            && let Some(c) = guard.as_mut()
        {
            c.invalidate_cell((*(cell as *const canvas::Cell)).bits);
        }
        if result != 0 && cell != 0 && caller == input::RUN_SITE.load(Ordering::Relaxed) {
            text::capture_run(cell);
        }
        result
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn trace_count(n: u32) -> u32 {
    match n {
        23 => DC.load(Ordering::Relaxed),
        27 => CELL.load(Ordering::Relaxed),
        _ => 0,
    }
}
mod cache;
mod canvas;
mod d3d11;
mod diag;
mod dragon;
mod glyph;
mod hooks;
mod input;
mod present;
mod rich;
mod text;
mod window;
