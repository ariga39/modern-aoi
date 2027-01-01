//! AGS polls ScreenToClient directly. Limit the coordinate adapter to
//! verified imports and the primary game HWND.
use crate::canvas::{Cell, Screen};
use aoi_assets::profile::{Adm, Module};
use std::sync::atomic::{AtomicUsize, Ordering};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::ScreenToClient,
    System::{
        LibraryLoader::{GetModuleHandleA, GetProcAddress},
        Memory::*,
    },
    UI::WindowsAndMessaging::GetCursorPos,
};

use crate::present::Viewport;
use windows_sys::Win32::{Graphics::Gdi::ClientToScreen, UI::WindowsAndMessaging::SetCursorPos};
static LOGICAL: AtomicUsize = AtomicUsize::new(0);
fn dimensions() -> (i32, i32) {
    let n = LOGICAL.load(Ordering::Relaxed);
    ((n & 65535) as i32, (n >> 16) as i32)
}
pub fn resize(hwnd: HWND, w: i32, h: i32) {
    if LOGICAL.swap(w as usize | ((h as usize) << 16), Ordering::Relaxed) == 0 {
        crate::window::attach(hwnd, w, h);
    }
}
impl Viewport {
    fn logical(self, p: &mut POINT, (w, h): (i32, i32)) -> bool {
        let axis = |a: i32, b: i32, n: i32, d: i32| ((a - b).clamp(0, d - 1) * n / d).min(n - 1);
        let inside =
            (self.x..self.x + self.w).contains(&p.x) && (self.y..self.y + self.h).contains(&p.y);
        p.x = axis(p.x, self.x, w, self.w);
        p.y = axis(p.y, self.y, h, self.h);
        inside
    }
    fn physical(self, p: &mut POINT, (w, h): (i32, i32)) {
        // Round up to the first pixel that maps back to this logical coordinate.
        let axis = |a: i32, n: i32, d: i32| ((a.clamp(0, n - 1) * d + n - 1) / n).min(d - 1);
        p.x = self.x + axis(p.x, w, self.w);
        p.y = self.y + axis(p.y, h, self.h);
    }
}
// Both callers applied ClientToScreen to a logical point.
unsafe extern "system" fn set_cursor(x: i32, y: i32) -> i32 {
    let hwnd = WINDOW.load(Ordering::Relaxed) as HWND;
    let mut p = POINT { x, y };
    unsafe {
        if let Some((vp, _)) = Viewport::client(hwnd)
            && dimensions().0 > 0
            && ScreenToClient(hwnd, &mut p) != 0
        {
            vp.physical(&mut p, dimensions());
            if ClientToScreen(hwnd, &mut p) == 0 {
                return 0;
            }
        }
        SetCursorPos(p.x, p.y)
    }
}
pub static RUN_SITE: AtomicUsize = AtomicUsize::new(0);
static WINDOW: AtomicUsize = AtomicUsize::new(0);
unsafe extern "system" fn logical_client(hwnd: HWND, p: *mut POINT) -> i32 {
    crate::diag::count("logical_client_calls");
    unsafe {
        crate::window::settle(hwnd);
        let ok = ScreenToClient(hwnd, p);
        if ok != 0 && hwnd as usize == WINDOW.load(Ordering::Relaxed) {
            if let Some((vp, _)) = Viewport::client(hwnd)
                && dimensions().0 > 0
            {
                vp.logical(&mut *p, dimensions());
            }
            crate::diag::poll();
        }
        ok
    }
}
// AGS 3.0 compares a temporary copy of the 1x viewport with its last
// DirectShow destination before calling IVideoWindow::SetWindowPosition.
// Leave every other AoiRectCmp caller and the source Screen untouched.
static RECT_CMP: AtomicUsize = AtomicUsize::new(0);
static MOVIE_SITE: AtomicUsize = AtomicUsize::new(0);

#[unsafe(naked)]
extern "system" fn movie_cmp(_a: *mut RECT, _b: *const RECT) -> i32 {
    core::arch::naked_asm!("push dword ptr [esp]", "jmp {}", sym movie_call)
}

fn movie_bounds(r: &mut RECT, v: Viewport) -> bool {
    if (r.left, r.top, r.right, r.bottom) != (0, 0, 800, 600) {
        return false;
    }
    *r = RECT {
        left: v.x,
        top: v.y,
        right: v.x + v.w,
        bottom: v.y + v.h,
    };
    true
}
#[test]
fn movie_and_mouse() {
    for (w, h) in [
        (1920, 1080),
        (1237, 947),
        (960, 720),
        (3840, 2160),
        (803, 603),
    ] {
        let v = Viewport::fit(w, h);
        let mut r = RECT {
            right: 800,
            bottom: 600,
            ..Default::default()
        };
        assert!(movie_bounds(&mut r, v));
        assert_eq!(
            (r.left, r.top, r.right, r.bottom),
            (v.x, v.y, v.x + v.w, v.y + v.h)
        );
        assert!(!movie_bounds(&mut r, v));
        for x in 0..800 {
            let mut p = POINT { x, y: x % 600 };
            v.physical(&mut p, (800, 600));
            assert!(v.logical(&mut p, (800, 600)));
            assert_eq!((p.x, p.y), (x, x % 600));
        }
        let mut p = POINT { x: -1, y: h };
        assert!(!v.logical(&mut p, (800, 600)));
        assert_eq!((p.x, p.y), (0, 599));
    }
}
extern "system" fn movie_call(caller: usize, a: *mut RECT, b: *const RECT) -> i32 {
    unsafe {
        if caller == MOVIE_SITE.load(Ordering::Relaxed) && !a.is_null() {
            let hwnd = WINDOW.load(Ordering::Relaxed) as HWND;
            if let Some((vp, _)) = Viewport::client(hwnd)
                && movie_bounds(&mut *a, vp)
            {
                crate::diag::count("movie_scaled");
            }
        }
        let compare: unsafe extern "system" fn(*const RECT, *const RECT) -> i32 =
            std::mem::transmute(RECT_CMP.load(Ordering::Acquire));
        compare(a, b)
    }
}

// Sounan uses AoiString2ByteIs for dialogue. Its CRT
// lead/trail tables follow the host ACP, even for CP932 script bytes.
unsafe extern "system" fn cp932_pair(p: *const u8) -> i32 {
    unsafe {
        if p.is_null() || !matches!(*p,0x81..=0x9f | 0xe0..=0xfc) {
            return 0;
        }
        i32::from(matches!(*p.add(1),0x40..=0x7e | 0x80..=0xfc))
    }
}

#[test]
fn cp932_dialogue_on_western_acp() {
    use windows_sys::Win32::Globalization::IsDBCSLeadByteEx;
    let pair = |bytes: &[u8; 2]| unsafe { cp932_pair(bytes.as_ptr()) != 0 };
    for lead in [0x81, 0x9f, 0xe0, 0xfc] {
        for trail in [0x40, 0x7e, 0x80, 0xfc] {
            assert!(pair(&[lead, trail]));
        }
        for trail in [0, 0x3f, 0x7f, 0xfd] {
            assert!(!pair(&[lead, trail]));
        }
    }
    for lead in [0, 0x41, 0x80, 0xa0, 0xa1, 0xdf, 0xfd] {
        assert!(!pair(&[lead, 0x41]));
    }
    let body = "表紙の色を選ぶ。";
    let source = format!("<s6e0u>{body}");
    let bytes = encoding_rs::SHIFT_JIS.encode(&source).0;
    // Model AGS's two-byte copy path. On a western CRT every byte
    // would otherwise go to the single-byte conversion branch.
    let mut assembled = b"<s6e0u>".to_vec();
    let mut rest = &bytes[assembled.len()..];
    for _ in body.chars() {
        let chunk: &[u8; 2] = rest.first_chunk().unwrap();
        assert_eq!(unsafe { IsDBCSLeadByteEx(1252, chunk[0]) }, 0);
        assert!(pair(chunk));
        assembled.extend_from_slice(chunk);
        rest = &rest[2..];
    }
    assert!(rest.is_empty());
    let captured = encoding_rs::SHIFT_JIS
        .decode_without_bom_handling_and_without_replacement(&assembled)
        .unwrap();
    assert_eq!(captured, source);
    let map = std::collections::HashMap::from([(body.to_owned(), "选择封面颜色。".to_owned())]);
    let (line, hit) = crate::rich::Line::translate(&captured, &map).unwrap();
    assert!(hit);
    assert_eq!(line.plain, "选择封面颜色。");
}

pub(crate) static LAYOUT: std::sync::LazyLock<Option<Adm>> =
    std::sync::LazyLock::new(|| Adm::decode(&std::env::var("MODERN_AOI_ADM").ok()?));
fn loaded(m: &Module) -> Option<HMODULE> {
    let name = std::ffi::CString::new(m.name.as_str()).ok()?;
    unsafe {
        let base = GetModuleHandleA(name.as_ptr().cast());
        m.matches(base.cast()).then_some(base)
    }
}
pub fn layout() -> Option<&'static Adm> {
    LAYOUT.as_ref().filter(|v| loaded(&v.engine).is_some())
}
pub fn known_title(s: &str) -> bool {
    ["巣作りドラゴン", "グリンスヴァール", "ＤＡＩＳＯＵＮＡＮ"]
        .iter()
        .any(|title| s.starts_with(title))
}
unsafe fn adapt(enable: bool) {
    unsafe {
        let Some(layout) = LAYOUT.as_ref() else {
            return;
        };
        let Some(ags) = loaded(&layout.engine) else {
            return;
        };
        let profile = &layout.ags;
        adapt_images(ags, layout, enable);
        RUN_SITE.store(
            if enable && profile.run_site != 0 {
                ags as usize + profile.run_site
            } else {
                0
            },
            Ordering::Relaxed,
        );
        if enable {
            crate::trace(format_args!("profile={}", layout.game));
        }
        let text = if layout.game == "sounan" {
            (
                profile.text,
                c"user32.dll",
                c"DrawTextExA",
                crate::text::draw_text as *const () as usize,
            )
        } else {
            (
                profile.text,
                c"gdi32.dll",
                c"ExtTextOutA",
                crate::text::ext_text as *const () as usize,
            )
        };
        for (rva, dll, name, adapter) in [
            (
                profile.client,
                c"user32.dll",
                c"ScreenToClient",
                logical_client as *const () as usize,
            ),
            (
                profile.font,
                c"gdi32.dll",
                c"CreateFontA",
                crate::text::create_font as *const () as usize,
            ),
            text,
            (
                profile.cursor,
                c"user32.dll",
                c"SetCursorPos",
                set_cursor as *const () as usize,
            ),
            (
                profile.message,
                c"user32.dll",
                c"MessageBoxA",
                crate::text::message as *const () as usize,
            ),
            (
                profile.pair,
                c"AoiLib.dll",
                c"_AoiString2ByteIs@4",
                cp932_pair as *const () as usize,
            ),
            (
                profile.movie,
                c"AoiLib.dll",
                c"_AoiRectCmp@8",
                movie_cmp as *const () as usize,
            ),
        ] {
            let movie = rva == profile.movie;
            if rva == 0 {
                continue;
            }
            let slot = ags.add(rva).cast::<usize>();
            let user = GetModuleHandleA(dll.as_ptr().cast());
            let Some(func) = GetProcAddress(user, name.as_ptr().cast()) else {
                return;
            };
            let original = func as usize;
            if movie && enable {
                MOVIE_SITE.store(ags.add(profile.movie_site) as usize, Ordering::Relaxed);
                RECT_CMP.store(original, Ordering::Release);
            }

            patch(slot, original, adapter, enable);
        }
        let scenario = loaded(&layout.scenario);
        if let Some(module) = scenario {
            if layout.game != "dragon" {
                crate::glyph::install(ags.cast(), profile, enable);
            }
            crate::dragon::install(module.cast(), ags.cast(), layout, enable);
        }
        if layout.game == "dragon" {
            let Some(aoi) = layout.library.as_ref().and_then(loaded) else {
                return;
            };
            let user = GetModuleHandleA(c"user32.dll".as_ptr().cast());
            let Some(msg) = GetProcAddress(user, c"MessageBoxA".as_ptr().cast()) else {
                return;
            };
            for (module, rva) in [
                (Some(aoi), layout.extra.message),
                (scenario, layout.imports.message),
            ] {
                if let Some(module) = module {
                    patch(
                        module.add(rva).cast(),
                        msg as usize,
                        crate::text::message as *const () as usize,
                        enable,
                    );
                }
            }
            if let Some(func) = GetProcAddress(aoi, c"AoiMessageBox".as_ptr().cast()) {
                RENDER_ERROR.store(ags.add(profile.render_error) as usize, Ordering::Relaxed);
                AOI_MESSAGE.store(func as usize, Ordering::Release);
                patch(
                    ags.add(profile.aoi_message).cast(),
                    func as usize,
                    dragon_message as *const () as usize,
                    enable,
                );
            }
        }
    }
}
pub(crate) unsafe fn patch(slot: *mut usize, original: usize, adapter: usize, enable: bool) {
    unsafe {
        let (from, to) = if enable {
            (original, adapter)
        } else {
            (adapter, original)
        };
        let mut old = 0;
        if *slot == from && VirtualProtect(slot.cast(), 4, PAGE_READWRITE, &mut old) != 0 {
            *slot = to;
            VirtualProtect(slot.cast(), 4, old, &mut old);
        }
    }
}

static AOI_MESSAGE: AtomicUsize = AtomicUsize::new(0);
static RENDER_ERROR: AtomicUsize = AtomicUsize::new(0);
// AoiMessageBox is variadic. Preserve the caller's stack for the tail call.
#[unsafe(naked)]
extern "C" fn dragon_message() {
    core::arch::naked_asm!("push ebp","push dword ptr [esp+4]","call {}","test eax,eax","jz 2f","jmp eax","2:","ret",sym message_target)
}
extern "system" fn message_target(caller: usize, frame: usize) -> usize {
    let original = AOI_MESSAGE.load(Ordering::Acquire);
    if caller == RENDER_ERROR.load(Ordering::Relaxed) {
        // Check the failed video render and its filename before suppressing a prompt.
        let (hr, path) = unsafe {
            (
                *((frame - 0x21c) as *const u32),
                std::ffi::CStr::from_ptr(*((frame + 8) as *const *const i8)).to_bytes(),
            )
        };
        crate::trace(format_args!(
            "Dragon RenderFile hr={hr:08x} file={}",
            String::from_utf8_lossy(path)
        ));
        if matches!(hr, 0x40242 | 0x40257 | 0x80040218 | 0x80040255) && is_opening(path) {
            crate::diag::count("indeo_skipped");
            return 0;
        }
    }
    original
}
fn is_opening(path: &[u8]) -> bool {
    use std::io::Read;
    // RenderFile receives the ANSI path converted with CP_ACP by AGS.
    use std::os::windows::ffi::OsStringExt;
    let mut wide = [0u16; 260];
    let n = unsafe {
        windows_sys::Win32::Globalization::MultiByteToWideChar(
            0,
            0,
            path.as_ptr(),
            path.len() as _,
            wide.as_mut_ptr(),
            260,
        )
    };
    let path = std::path::PathBuf::from(std::ffi::OsString::from_wide(&wide[..n as usize]));
    let mut header = [0; 116];
    path.file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("dragon.avi"))
        && std::fs::File::open(path)
            .and_then(|mut f| f.read_exact(&mut header))
            .is_ok()
        && &header[0..4] == b"RIFF"
        && &header[8..12] == b"AVI "
        && header[108..].eq_ignore_ascii_case(b"vidsiv50")
}
pub unsafe fn attach(hwnd: usize) {
    WINDOW.store(hwnd, Ordering::Relaxed);
    unsafe { adapt(true) }
}
pub unsafe fn detach() {
    let hwnd = WINDOW.swap(0, Ordering::Relaxed);
    if hwnd != 0 {
        LOGICAL.store(0, Ordering::Relaxed);
        crate::window::detach(hwnd as _);
    }
    unsafe { adapt(false) }
}
pub unsafe fn get_mouse(s: Screen, x: *mut i32, y: *mut i32) -> i32 {
    unsafe {
        if x.is_null() || y.is_null() {
            return 0;
        }
        crate::diag::poll();
        let mut p = POINT::default();
        crate::window::settle(s.hwnd as _);
        let Some((vp, _)) = Viewport::client(s.hwnd as _) else {
            return 0;
        };
        if GetCursorPos(&mut p) == 0
            || ScreenToClient(s.hwnd as _, &mut p) == 0
            || s.zx <= 0
            || s.zy <= 0
            || s.vw <= 0
            || s.vh <= 0
        {
            return 0;
        }
        let inside = vp.logical(&mut p, (s.vw, s.vh));
        *x = ((p.x - s.dx) * 100 / s.zx + s.sx).clamp(0, s.vw - 1);
        *y = ((p.y - s.dy) * 100 / s.zy + s.sy).clamp(0, s.vh - 1);
        i32::from(inside)
    }
}

static IPF: AtomicUsize = AtomicUsize::new(0);
static BMP: AtomicUsize = AtomicUsize::new(0);

unsafe fn adapt_images(ags: HMODULE, layout: &Adm, enable: bool) {
    unsafe {
        let ipf = GetModuleHandleA(c"ipf33.dll".as_ptr().cast());
        if ipf.is_null() {
            return;
        }
        let bind = |module: HMODULE, rva, ordinal, original: &AtomicUsize, adapter| {
            if let Some(f) = GetProcAddress(ipf, ordinal as *const u8) {
                original.store(f as usize, Ordering::Release);
                patch(module.add(rva).cast(), f as usize, adapter, enable);
            }
        };
        let read = read_ipf as *const () as usize;
        bind(ags, layout.ags.image, 6, &IPF, read);
        if layout.game == "sounan"
            && let Some(agm) = layout.library.as_ref().and_then(loaded)
        {
            bind(agm, layout.extra.image, 6, &IPF, read);
            bind(
                agm,
                layout.extra.bmp,
                8,
                &BMP,
                read_bmp as *const () as usize,
            );
        }
    }
}
unsafe fn image_result(path: *const u8, cell: *const Cell, result: i32) -> i32 {
    if result != 0
        && !path.is_null()
        && !cell.is_null()
        && let Some(canvas) = crate::hooks::MAIN
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_mut()
    {
        let bits = unsafe { (*cell).bits };
        let bytes = unsafe { std::ffi::CStr::from_ptr(path.cast()) }.to_bytes();
        let key = crate::cache::resource_key(&encoding_rs::SHIFT_JIS.decode(bytes).0);
        canvas.invalidate_cell(bits);
        canvas.resources.insert(bits, key);
        crate::diag::count("ipf_read_tracked");
    }
    result
}
unsafe extern "system" fn read_ipf(path: *const u8, cell: *mut Cell) -> i32 {
    unsafe {
        let read: extern "system" fn(*const u8, *mut Cell) -> i32 =
            std::mem::transmute(IPF.load(Ordering::Acquire));
        image_result(path, cell, read(path, cell))
    }
}
unsafe extern "system" fn read_bmp(path: *const u8, cell: *mut Cell, flags: u32) -> i32 {
    unsafe {
        let read: extern "system" fn(*const u8, *mut Cell, u32) -> i32 =
            std::mem::transmute(BMP.load(Ordering::Acquire));
        image_result(path, cell, read(path, cell, flags))
    }
}
