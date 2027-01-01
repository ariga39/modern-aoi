#![cfg(target_arch = "x86")]
mod com;
mod config;
mod dialogue;
mod harness;
mod hooks;
mod script;
mod text;
mod window;
fn hd() -> bool {
    config::get().hd
}
macro_rules! counters {
    ($($name:ident),+) => {
        #[allow(non_upper_case_globals)]
        mod counters {
            use std::sync::atomic::{AtomicU32,Ordering};
            $(pub static $name:AtomicU32=AtomicU32::new(0);)+
            pub fn totals(){
                $(crate::log(format_args!("{}\t{}\tfinal",stringify!($name),$name.load(Ordering::Relaxed)));)+
                crate::diagnostics::flush();
            }
        }
    };
}
counters!(
    present_calls,
    resize_events,
    fullscreen_toggles,
    hd_hit_by_path,
    hd_hit_by_crc,
    hd_miss,
    hd_tile_hits,
    hd_tile_misses,
    hd_gpu_uploads,
    text_eligible,
    text_skip_missing_glyph,
    text_skip_unmatched_layout,
    hd_text_uploads,
    hd_text_binds,
    hd_text_fallbacks,
    agf_opened,
    surface_locks,
    surface_levels,
    script_box_opened,
    script_entry_loaded,
    context_resolved,
    context_unresolved,
    context_ambiguous,
    translation_hit_context,
    translation_hit_multiline,
    translation_suppressed_lines,
    translation_hit_ui,
    translation_hit_legacy,
    translation_stale_source,
    hd_gpu_binds,
    hd_lru_evictions
);
macro_rules! tick {
    ($name:ident) => {{
        let n = crate::counters::$name.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        if n <= 8 || n.is_power_of_two() {
            crate::log(format_args!("{}\t{n}", stringify!($name)));
        }
        n
    }};
}
pub(crate) use tick;
mod identity;
use identity::*;
use std::{
    ffi::{CString, OsString, c_void},
    fs::{File, OpenOptions},
    io::Write,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::PathBuf,
    sync::{Mutex, OnceLock},
};
use windows_sys::Win32::System::{LibraryLoader::*, Memory::*};

type Entry = unsafe extern "system" fn(u32, u32, u32, u32, u32, u32) -> u32;
static ENTRY: OnceLock<Option<Entry>> = OnceLock::new();
mod diagnostics;
use diagnostics::{LOG, log};
#[cfg(not(test))]
std::arch::global_asm!(".globl _acv_entry","_acv_entry:","jmp {}",sym forward);

unsafe extern "system" fn forward(a: u32, b: u32, c: u32, d: u32, e: u32, f: u32) -> u32 {
    match ENTRY.get_or_init(|| unsafe { load() }) {
        Some(call) if a == 0x20 && (hd() || harness::enabled()) => {
            com::texture::dispatch(d, e, || unsafe { call(a, b, c, d, e, f) })
        }
        Some(call) => unsafe { call(a, b, c, d, e, f) },
        None => 0,
    }
}

unsafe fn load() -> Option<Entry> {
    unsafe {
        let mut module = std::ptr::null_mut();
        if GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_PIN,
            forward as *const _,
            &mut module,
        ) == 0
        {
            return None;
        }
        let mut buf = [0; 32768];
        let len = GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32) as usize;
        if len == 0 || len == buf.len() {
            return None;
        }
        let path =
            PathBuf::from(OsString::from_wide(&buf[..len])).with_file_name("acv_d3d92_backup.dll");
        use std::os::windows::fs::OpenOptionsExt;
        let mut file = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .ok()?;
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut file, &mut bytes).ok()?;
        if !ORIGINALS.contains(&digest(&bytes).as_str()) {
            return None;
        }
        let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        let backup = LoadLibraryW(wide.as_ptr());
        if backup.is_null() {
            return None;
        }
        let call = GetProcAddress(backup, CString::new(EXPORT).ok()?.as_ptr().cast())?;
        config::init(path.parent()?);
        if let Some(dir) = &config::get().diag_dir
            && let Ok(file) = OpenOptions::new()
                .create(true)
                .append(true)
                .open(dir.join("diag.tsv"))
        {
            diagnostics::start(file);
            log(format_args!(
                "{}\tfirst dispatch\tactive={:p}",
                std::str::from_utf8(MARKER).ok()?,
                windows_sys::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow()
            ));
        }
        if harness::headless() && !hooks::audio::mute(&config::get().game_dir) {
            log(format_args!("headless_mute_failed"));
            return None;
        }
        if config::get().save_dir.is_some() && !hooks::install_saves(module, backup) {
            log(format_args!("save_redirect_failed"));
            return None;
        }
        harness::start();
        if hd() || LOG.get().is_some() || harness::active() {
            if hd() {
                window::dpi();
            }
            window::observe(windows_sys::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow());
            hooks::install(module, backup);
            if !com::observe(backup, &bytes) {
                log(format_args!("Direct3DCreate9\tunavailable"))
            }
        }
        Some(std::mem::transmute::<
            unsafe extern "system" fn() -> isize,
            Entry,
        >(call))
    }
}

// Locate a named PE32 import. The caller verifies its resolved address.
unsafe fn slot(base: *mut c_void, data: &[u8], dll: &[u8], symbol: &[u8]) -> Option<*mut usize> {
    use object::{
        LittleEndian as Le,
        pe::ImageNtHeaders32,
        read::pe::{Import, PeFile32},
    };
    let pe = PeFile32::parse(data).ok()?;
    let imports = pe.import_table().ok()??;
    for item in imports.descriptors().ok()? {
        let desc = item.ok()?;
        if !imports
            .name(desc.name.get(Le))
            .ok()?
            .eq_ignore_ascii_case(dll)
        {
            continue;
        }
        let mut thunks = imports.thunks(desc.original_first_thunk.get(Le)).ok()?;
        let mut index = 0;
        while let Some(t) = thunks.next::<ImageNtHeaders32>().ok()? {
            if let Import::Name(_, n) = imports.import::<ImageNtHeaders32>(t).ok()?
                && n == symbol
            {
                return Some(unsafe {
                    base.byte_add(desc.first_thunk.get(Le) as usize)
                        .cast::<usize>()
                        .add(index)
                });
            }
            index += 1;
        }
    }
    None
}

unsafe fn replace(slot: *mut usize, value: usize) -> bool {
    unsafe {
        let mut old = 0;
        if VirtualProtect(slot.cast(), 4, PAGE_READWRITE, &mut old) == 0 {
            return false;
        }
        std::sync::atomic::AtomicUsize::from_ptr(slot)
            .store(value, std::sync::atomic::Ordering::Release);
        VirtualProtect(slot.cast(), 4, old, &mut old);
        true
    }
}
