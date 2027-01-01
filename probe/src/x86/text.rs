use super::{Cell, LoadLibraryA, ordinal};
use aoi_assets::hd::load_png;
use encoding_rs::SHIFT_JIS;
use std::{
    mem::transmute,
    path::Path,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::*};

type Create = extern "system" fn(
    i32,
    i32,
    i32,
    i32,
    i32,
    u32,
    u32,
    u32,
    u32,
    u32,
    u32,
    u32,
    u32,
    *const u8,
) -> HFONT;
type Ext = extern "system" fn(HDC, i32, i32, u32, *const RECT, *const u8, u32, *const i32) -> i32;

unsafe fn layout(ags: usize, profile: &str) -> aoi_assets::profile::Adm {
    let v = aoi_assets::profile::Adm::decode(&std::env::var("MODERN_AOI_ADM").unwrap())
        .expect("Invalid ADM layout");
    assert_eq!(
        v.game,
        if profile.is_empty() {
            "dragon"
        } else {
            profile
        }
    );
    assert!(unsafe { v.engine.matches(ags as _) });
    if let Some(lib) = &v.library {
        let name = std::ffi::CString::new(lib.name.as_str()).unwrap();
        assert!(unsafe { lib.matches(super::GetModuleHandleA(name.as_ptr().cast()) as _) });
    }
    v
}
pub unsafe fn verify(proxy: usize, profile: &str) {
    unsafe {
        let ags = LoadLibraryA(c".\\AGS.dll".as_ptr().cast());
        assert_ne!(ags, 0, "{}", std::io::Error::last_os_error());
        let old = profile == "sounan";
        if old {
            assert_ne!(
                LoadLibraryA(c".\\Agm.dll".as_ptr().cast()),
                0,
                "Agm load failed"
            );
        }
        let layout = layout(ags, profile);
        let a = &layout.ags;
        let agm = super::GetModuleHandleA(c"Agm.dll".as_ptr().cast());
        let agm_slots = || {
            old.then(|| {
                [layout.extra.image, layout.extra.bmp].map(|rva| *((agm + rva) as *const usize))
            })
        };
        let saved_agm = agm_slots();
        let green = profile == "green";
        let [font_slot, text_slot, client_slot] = [a.font, a.text, a.client];
        let slots = || {
            [
                (ags + font_slot) as *const usize,
                (ags + text_slot) as *const usize,
                (ags + client_slot) as *const usize,
            ]
            .map(|p| *p)
        };
        let image_slot = || *((ags + a.image) as *const usize);
        let original_image = image_slot();
        let saved = slots();
        let pair_slot = || old.then(|| *((ags + a.pair) as *const usize));
        let saved_pair = pair_slot();
        let start: extern "system" fn(u32, HWND, i32, i32, i32, i32) -> usize =
            transmute(ordinal(proxy, 3));
        let end: extern "system" fn(usize) = transmute(ordinal(proxy, 4));
        let mask: extern "system" fn(usize, i32) -> i32 = transmute(ordinal(proxy, 7));
        let refresh: extern "system" fn(usize, HDC, *const RECT) = transmute(ordinal(proxy, 16));
        let getdc: extern "system" fn(usize) -> HDC = transmute(ordinal(proxy, 23));
        let create: extern "system" fn(&mut Cell, i32, i32) -> i32 = transmute(ordinal(proxy, 27));
        let delete: extern "system" fn(*mut Cell) = transmute(ordinal(proxy, 29));
        let draw: extern "system" fn(usize, i32, i32, &Cell, *const RECT, u32) -> i32 =
            transmute(ordinal(proxy, 18));
        let set: extern "system" fn(
            *mut Cell,
            *const RECT,
            *const u8,
            i32,
            i32,
            *const u8,
            u32,
            u32,
        ) -> i32 = transmute(ordinal(proxy, 37));
        let out = Path::new("../probe-text");
        std::fs::create_dir_all(out).unwrap();
        let hd = out.join("hd");
        std::fs::create_dir_all(&hd).unwrap();
        std::env::set_var("MODERN_AOI_HD_DIR", &hd);
        std::fs::create_dir_all("ev").unwrap();
        let fixture = crate::fixture::iph();
        std::fs::write("ev/r1.iph", &fixture).unwrap();
        // Deliberately absent from the CRC namespace.
        let file = "path-only.png";
        aoi_assets::hd::RgbaImage::new(6, 2)
            .save(hd.join(file))
            .unwrap();
        std::fs::write(hd.join("manifest.tsv"),format!("archive\tentry\twidth\theight\tx\ty\tframe_w\tframe_h\tkey\tfile\nev\tr1.iph\t3\t1\t0\t0\t3\t1\tnone\t{file}\n")).unwrap();
        let pixels = [0xffffu16, 0x7fff, 0, 0xffff];
        if old {
            use aoi_assets::hd::{Rgba, RgbaImage, texture_name};
            RgbaImage::from_pixel(8, 2, Rgba([255; 4]))
                .save(hd.join(texture_name(4, 1, &pixels)))
                .unwrap();
        }
        std::env::set_var("MODERN_AOI_DUMP_DIR", out);
        std::env::remove_var("MODERN_AOI_FONT");
        let map = out.join("dialogue.tsv");
        std::fs::write(&map,"観測班長。\t班長。\n巣作り\t筑巢\n明日の観測予定表です。\t明天的天文観測計画表。\n夜明け前に東の丘で集合してください。\t請大家明天天亮以前在東面的山丘集合。\n残像試験\t一\n表紙の色を選ぶ。\t选择封面颜色。\n色見本\t<s7c5e0>夜空<s5c7>中的<s7c4u>第一颗星<s5c2>已经升起\n改行見本\t<s5c7>沿着湖岸的小路一直走到远处的灯塔，你会看见一座浅蓝色的小屋。<c4>穿过花园以后，<c7>请把信交给门前那位戴着草帽的老人。\n幅見本\t<s6c5>确认保存当前游戏进度\n").unwrap();
        let diag = std::path::PathBuf::from(std::env::var_os("MODERN_AOI_DIAG_DIR").unwrap())
            .join("diag.tsv");
        for mode in old
            .then_some("default")
            .into_iter()
            .chain(["text", "unicode"])
        {
            if mode == "unicode" {
                std::env::set_var("MODERN_AOI_TEXT_MAP", &map)
            } else {
                std::env::remove_var("MODERN_AOI_TEXT_MAP")
            }
            let title = if old {
                "ＤＡＩＳＯＵＮＡＮ"
            } else if green {
                "グリンスヴァールの森の中"
            } else {
                "巣作りドラゴン"
            };
            let sjis = SHIFT_JIS.encode(&format!("{title}\0")).0.into_owned();
            let window = CreateWindowExA(
                WS_EX_NOACTIVATE,
                c"STATIC".as_ptr().cast(),
                sjis.as_ptr(),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                640,
                480,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            );
            assert!(!window.is_null());
            let (w, h) = if profile.is_empty() {
                (640, 480)
            } else {
                (800, 600)
            };
            if mode == "default" {
                std::env::remove_var("MODERN_AOI_BACKEND");
                let screen = start(0x43000000, window, w, h, w, h);
                assert_ne!(screen, 0);
                refresh(screen, null_mut(), null());
                end(screen);
                DestroyWindow(window);
                let report = std::fs::read_to_string(&diag).unwrap();
                assert!(report.lines().any(|l| l == "present_backend\tgdi"));
                assert!(!report.lines().any(
                    |l| l.starts_with("present_fallback\t") || l.starts_with("present_d3d11\t")
                ));
                std::fs::write(out.join("default-gdi.tsv"), report).unwrap();
                println!("ADM40 unset backend: GDI without D3D11 or fallback");
                std::env::set_var("MODERN_AOI_BACKEND", "d3d11");
                continue;
            }
            if mode == "unicode" {
                super::window::fail_device(proxy);
                std::env::set_var("MODERN_AOI_FULLSCREEN", "1");
            }
            let screen = start(0x43000000, window, w, h, w, h);
            if mode == "unicode" {
                assert_ne!(GetWindowLongW(window, GWL_STYLE) as u32 & WS_POPUP, 0);
                SendMessageW(window, WM_SYSKEYDOWN, 13, 1 << 29);
                assert_eq!(GetWindowLongW(window, GWL_STYLE) as u32 & WS_POPUP, 0);
            }
            let mut client_rect = RECT::default();
            assert_ne!(GetClientRect(window, &mut client_rect), 0);
            let (cw, ch) = (client_rect.right, client_rect.bottom);
            assert!(cw > 0 && ch > 0 && cw <= w * 2 && ch <= h * 2 && (cw * 3 - ch * 4).abs() < 4);
            assert_ne!(screen, 0);
            let mut caption = [0; 128];
            let len = GetWindowTextW(window, caption.as_mut_ptr(), 128);
            assert_eq!(String::from_utf16_lossy(&caption[..len as usize]), title);
            mask(screen, 0);
            assert_ne!(image_slot(), original_image);
            if let Some([ipf, bmp]) = agm_slots() {
                assert_eq!(ipf, image_slot());
                assert_ne!(bmp, saved_agm.unwrap()[1]);
                let read: extern "system" fn(*const u8, &mut Cell, u32) -> i32 = transmute(bmp);
                let mut cell = [0; 10];
                assert_eq!(read(c"sample.bmp".as_ptr().cast(), &mut cell, 0), 1);
                delete(&mut cell);
            }
            let read: extern "system" fn(*const u8, &mut Cell) -> i32 = transmute(image_slot());
            let mut sample = [0; 10];
            assert_eq!(read(c"ev\\r1.iph".as_ptr().cast(), &mut sample), 1);
            assert_ne!(draw(screen, 0, 0, &sample, null(), 0), 0);
            delete(&mut sample);
            let hooks = slots();
            for i in 0..3 {
                assert_ne!(hooks[i], saved[i], "AGS slot {i}")
            }
            let font: Create = transmute(hooks[0]);
            let client: extern "system" fn(HWND, *mut POINT) -> i32 = transmute(hooks[2]);
            if mode != "unicode" {
                // Reproduce Green restoring its native dimensions after ADM_Start.
                // Only the first visible poll may reconcile the launch size.
                ShowWindow(window, SW_SHOWNOACTIVATE);
                let mut outer = RECT::default();
                assert_ne!(GetWindowRect(window, &mut outer), 0);
                let resize = |width, height| {
                    assert_ne!(
                        SetWindowPos(
                            window,
                            null_mut(),
                            0,
                            0,
                            outer.right - outer.left - cw + width,
                            outer.bottom - outer.top - ch + height,
                            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                        ),
                        0
                    );
                };
                for expected in [(cw, ch), (w, h)] {
                    resize(w, h);
                    assert_ne!(client(window, &mut POINT::default()), 0);
                    assert_ne!(GetClientRect(window, &mut client_rect), 0);
                    assert_eq!((client_rect.right, client_rect.bottom), expected);
                }
                ShowWindow(window, SW_HIDE);
                resize(cw, ch);
            }
            for (x, y) in [(0, 0), (2 * w - 1, 2 * h - 1), (2 * w, 2 * h), (-1, -1)] {
                let mut point = POINT { x, y };
                assert_ne!(ClientToScreen(window, &mut point), 0);
                assert_ne!(client(window, &mut point), 0);
                assert_eq!(
                    (point.x, point.y),
                    (
                        if x <= 0 { 0 } else { w - 1 },
                        if y <= 0 { 0 } else { h - 1 }
                    )
                );
            }
            let ext: Ext = transmute(hooks[1]);
            let dc = getdc(screen);
            let face = c"MS Gothic".as_ptr().cast();
            let f = font(-24, 0, 0, 0, 400, 0, 0, 0, 128, 0, 0, 0, 0, face);
            assert!(!f.is_null());
            let prev = SelectObject(dc, f);
            SetBkMode(dc, TRANSPARENT as _);
            SetTextColor(dc, 0xffffff);
            let region = |y: i32, line: &str, width: i32, height: i32| {
                let bytes = SHIFT_JIS.encode(line).0;
                let mut rect = RECT {
                    left: 32,
                    top: y,
                    right: 32 + width,
                    bottom: y + height,
                };
                if old {
                    let draw: extern "system" fn(
                        HDC,
                        *mut u8,
                        i32,
                        *mut RECT,
                        u32,
                        *mut DRAWTEXTPARAMS,
                    ) -> i32 = transmute(hooks[1]);
                    let mut buf = bytes.into_owned();
                    // Sounan also draws cached glyphs on a separate monochrome DC.
                    let scratch = CreateCompatibleDC(dc);
                    let bitmap = CreateBitmap(256, 256, 1, 1, null());
                    let saved_bitmap = SelectObject(scratch, bitmap);
                    let mut box_rect = RECT {
                        left: 0,
                        top: 0,
                        right: 256,
                        bottom: 256,
                    };
                    assert_ne!(
                        draw(
                            scratch,
                            buf.as_mut_ptr(),
                            buf.len() as i32,
                            &mut box_rect,
                            0x28,
                            null_mut()
                        ),
                        0
                    );
                    SelectObject(scratch, saved_bitmap);
                    DeleteObject(bitmap);
                    DeleteDC(scratch);
                    assert_ne!(
                        draw(
                            dc,
                            buf.as_mut_ptr(),
                            buf.len() as i32,
                            &mut rect,
                            0x28,
                            null_mut()
                        ),
                        0
                    );
                    return;
                }
                assert_ne!(
                    ext(
                        dc,
                        32,
                        y,
                        ETO_CLIPPED,
                        &rect,
                        bytes.as_ptr(),
                        bytes.len() as _,
                        null()
                    ),
                    0
                );
            };
            let run = |y, line: &str| region(y, line, 576, 42);
            region(443, "<q>未対応", 240, 36);
            region(8, "色見本", 576, 48);
            region(234, "改行見本", 540, 90);
            region(396, "幅見本", 158, 24);
            if let Some(address) = pair_slot() {
                assert_ne!(Some(address), saved_pair);
                let pair: extern "system" fn(*const u8) -> i32 = transmute(address);
                // Walk the marked line using the actual AGS import. A missed
                // pair would enter the single-byte width conversion branch.
                let bytes = SHIFT_JIS.encode("<s6e0u>表紙の色を選ぶ。\0").0;
                let mut assembled = b"<s6e0u>".to_vec();
                let mut rest = &bytes[assembled.len()..];
                while rest[0] != 0 {
                    assert_eq!(pair(rest.as_ptr()), 1);
                    assembled.extend_from_slice(&rest[..2]);
                    rest = &rest[2..];
                }
                assert_eq!(pair(rest.as_ptr()), 0);
                run(500, &SHIFT_JIS.decode(&assembled).0);
            }
            if profile.is_empty() {
                let fixture = super::GetProcAddress(proxy, c"context_fixture".as_ptr().cast());
                assert_ne!(
                    fixture, 0,
                    "build adm41 with context-probe for the regression host"
                );
                let run_fixture: extern "C" fn(HDC, bool) = transmute(fixture);
                run_fixture(dc, mode == "unicode");
            } else {
                let address = super::GetProcAddress(proxy, c"glyph_fixture".as_ptr().cast());
                assert_ne!(address, 0);
                let capture: extern "C" fn(usize, bool, bool, bool) = transmute(address);
                let raw = SHIFT_JIS.encode("はい\0").0;
                let tagged = SHIFT_JIS
                    .encode(if old {
                        "<s6e0u>はい\0"
                    } else {
                        "<s6><u>はい\0"
                    })
                    .0;
                for i in 0..2 {
                    let mut resource = [0u32; 12];
                    resource[11] = tagged.as_ptr() as u32;
                    let ptr = resource.as_mut_ptr().cast::<Cell>();
                    assert_ne!(create(&mut *ptr, 120, 28), 0);
                    (*ptr)[7] = 0;
                    std::slice::from_raw_parts_mut((*ptr)[8] as *mut u16, 120 * 28).fill(0);
                    assert_ne!(set(ptr, null(), face, 24, 12, raw.as_ptr(), 0x7fff, 0), 0);
                    capture(ptr as usize, old, mode == "unicode", i == 1);
                    assert_ne!(draw(screen, 32 + i * 144, 105, &*ptr, null(), 0), 0);
                    delete(ptr);
                }
            }
            run(72, "Screen   /   巣作りドラゴン");
            // Exercise the real Dragon run splitter with three lines in one call.
            if green || old {
                for (y, t) in [
                    (135, "観測班長。"),
                    (163, "明日の観測予定表です。"),
                    (191, "夜明け前に東の丘で集合してください。"),
                ] {
                    if old {
                        run(y, t);
                        continue;
                    }
                    let text: extern "C" fn(HDC, &RECT, i32, i32, &RECT, *const u8, i32) -> i32 =
                        transmute(ags + a.probe_text);
                    let clip = RECT {
                        left: 0,
                        top: 0,
                        right: w,
                        bottom: h,
                    };
                    let area = RECT {
                        left: 0,
                        top: 0,
                        right: 576,
                        bottom: 42,
                    };
                    let bytes = SHIFT_JIS.encode(t).0;
                    assert_ne!(
                        text(dc, &clip, 32, y, &area, bytes.as_ptr(), bytes.len() as i32),
                        0
                    );
                }
            } else {
                let ags_text: extern "C" fn(usize, i32, i32, *const usize, *const RECT, i32, i32) =
                    transmute(ags + a.probe_text);
                let lines=SHIFT_JIS.encode("観測班長。\n明日の観測予定表です。\n夜明け前に東の丘で集合してください。\0").0;
                let mut resource = [0usize; 15];
                resource[13] = 6; // AGS half-width table slot, 14 logical pixels
                resource[14] = lines.as_ptr() as usize;
                let area = RECT {
                    left: 0,
                    top: 0,
                    right: 576,
                    bottom: 120,
                };
                ags_text(screen, 32, 135, resource.as_ptr(), &area, 16, 0);
            }
            SelectObject(dc, prev);
            DeleteObject(f);
            let mut cell = [0; 10];
            assert_eq!(create(&mut cell, 576, 56), 1);
            delete(null_mut());
            assert_eq!(
                set(
                    null_mut(),
                    null(),
                    face,
                    30,
                    15,
                    c"A".as_ptr().cast(),
                    0x7fff,
                    0
                ),
                0
            );
            assert_eq!(set(&mut cell, null(), face, 30, 15, null(), 0x7fff, 0), 0);
            cell[7] = 0;
            for (x, t) in [(0, "Cell   /   "), (152, "巣作りドラゴン")] {
                let value = SHIFT_JIS.encode(&format!("{t}\0")).0.into_owned();
                let r = RECT {
                    left: x,
                    top: 0,
                    right: 576,
                    bottom: 56,
                };
                assert_eq!(
                    set(&mut cell, &r, face, 30, 15, value.as_ptr(), 0x7fff, 0),
                    1
                );
            }
            for (index, ch) in ["巣", "作", "り"].iter().enumerate() {
                let left = 460 + index as i32 * 24;
                let rect = RECT {
                    left,
                    top: 4,
                    right: left + 24,
                    bottom: 28,
                };
                let value = SHIFT_JIS.encode(&format!("{ch}\0")).0.into_owned();
                assert_eq!(
                    set(&mut cell, &rect, face, 24, 12, value.as_ptr(), 0x7fff, 0),
                    1
                );
            }
            // Reuse a vector-labelled buffer for each native effect. Each
            // thumbnail must match the resulting 1x pixels at both scales.
            let copy: extern "system" fn(&mut Cell, i32, i32, &Cell, *const RECT, u32) -> i32 =
                transmute(ordinal(proxy, 30));
            let clear: extern "system" fn(&mut Cell, *const RECT, u32) -> i32 =
                transmute(ordinal(proxy, 31));
            let line: extern "system" fn(&mut Cell, i32, i32, i32, i32, u32) -> i32 =
                transmute(ordinal(proxy, 39));
            let roll: extern "system" fn(&mut Cell, i32, i32, i32, i32, i32, i32) -> i32 =
                transmute(ordinal(proxy, 40));
            let zoom: extern "system" fn(&mut Cell, &RECT, &RECT) -> i32 =
                transmute(ordinal(proxy, 41));
            let mut swatch = [0; 10];
            assert_eq!(create(&mut swatch, 28, 28), 1);
            std::slice::from_raw_parts_mut(swatch[8] as *mut u16, 28 * 28).fill(0x1f);
            let mut tile = [0; 10];
            assert_eq!(create(&mut tile, 96, 36), 1);
            tile[7] = 0;
            let src = RECT {
                left: 0,
                top: 0,
                right: 28,
                bottom: 28,
            };
            let dst = RECT {
                left: 50,
                top: 3,
                right: 90,
                bottom: 33,
            };
            for i in 0..5 {
                std::ptr::write_bytes(tile[8] as *mut u16, 0, 96 * 36);
                assert_eq!(
                    set(
                        &mut tile,
                        &src,
                        face,
                        24,
                        12,
                        c"A".as_ptr().cast(),
                        0x7fff,
                        0
                    ),
                    1
                );
                let bits = tile[8] as *const u16;
                let words = || std::slice::from_raw_parts(bits, 96 * 36).to_vec();
                let before = words();
                let ok = match i {
                    0 => clear(&mut tile, &dst, 0x3e0),
                    1 => copy(&mut tile, 50, 0, &swatch, null(), 0),
                    2 => line(&mut tile, 0, 0, 94, 34, 0x7c00),
                    3 => roll(&mut tile, 70, 16, 14, 14, 13, 0),
                    _ => zoom(&mut tile, &dst, &src),
                };
                assert_eq!(ok, 1, "effect {i}");
                assert!(before != words(), "no change for effect {i}");
                assert_eq!(
                    draw(screen, 32 + i * 110, 294, &tile, null(), 0x80000000),
                    1
                );
            }
            delete(&mut tile);
            delete(&mut swatch);
            if profile.is_empty() {
                // Native ink replaces bit 15. A shorter translation must leave
                // the entire unused part of the translucent panel uniform.
                let mut panel = [0; 10];
                assert_eq!(create(&mut panel, 160, 72), 1);
                panel[7] = 0;
                std::slice::from_raw_parts_mut(panel[8] as *mut u16, 160 * 72).fill(0xfc00);
                let caption = SHIFT_JIS.encode("残像試験\0").0;
                assert_eq!(
                    set(
                        &mut panel,
                        null(),
                        face,
                        24,
                        12,
                        caption.as_ptr(),
                        0x7fff,
                        0
                    ),
                    1
                );
                assert_eq!(draw(screen, 464, 402, &panel, null(), 0), 1);
                delete(&mut panel);
            }
            if old {
                let draw3: extern "system" fn(
                    usize,
                    i32,
                    i32,
                    &Cell,
                    *const RECT,
                    u32,
                    i32,
                    u32,
                    i32,
                ) -> i32 = transmute(ordinal(proxy, 68));
                assert_eq!(draw3(screen, 32, 336, &cell, null(), cell[7], 16, 0, 8), 1);
                let mut sample = [0; 10];
                assert_eq!(create(&mut sample, 4, 1), 1);
                std::ptr::copy_nonoverlapping(pixels.as_ptr(), sample[8] as *mut u16, 4);
                for alpha in [0, 4, 8, 12, 16] {
                    assert_eq!(
                        draw3(screen, 32, 420 + alpha, &sample, null(), 0, 16, 0, alpha),
                        1
                    );
                }
                delete(&mut sample);
            } else {
                assert_eq!(draw(screen, 32, 336, &cell, null(), cell[7]), 1);
            }
            refresh(screen, null_mut(), null());
            super::window::verify(proxy, ags, &layout, window, screen, mode == "unicode");
            let mut skipped = false;
            if mode == "text" && profile.is_empty() {
                let mut movie = [window as usize, 0, 0, 0, 0, 0];
                let play: extern "thiscall" fn(*mut usize, *const u8) -> i32 =
                    transmute(ags + a.play);
                let stop: extern "thiscall" fn(*mut usize) = transmute(ags + a.stop);
                let result = play(movie.as_mut_ptr(), c"dragon.avi".as_ptr().cast());
                stop(movie.as_mut_ptr());
                skipped = result == 0;
                println!("Dragon AGS DirectShow result={result}");
            }
            delete(&mut cell);
            end(screen);
            let metrics = std::fs::read_to_string(&diag).unwrap();
            if mode == "text" {
                assert!(metrics.lines().any(|l| l == "present_backend\td3d11"));
            }
            for effect in ["copy", "clear", "line", "roll", "zoom"] {
                let key = format!("{effect}_cell_calls\t");
                assert!(
                    metrics.lines().any(|l| l
                        .strip_prefix(&key)
                        .is_some_and(|n| n.parse::<u64>().unwrap() > 0)),
                    "{key}"
                );
            }
            if skipped {
                assert!(metrics.lines().any(|l| l == "indeo_skipped\t1"));
            }
            DestroyWindow(window);
            assert_eq!(original_image, image_slot());
            assert_eq!(saved_agm, agm_slots());
            assert_eq!(saved, slots());
            assert_eq!(saved_pair, pair_slot());
            if old && mode == "unicode" {
                let log =
                    std::fs::read_to_string(diag.with_file_name("captured_text.tsv")).unwrap();
                assert!(
                    log.lines()
                        .any(|l| l.ends_with("\t<s6e0u>表紙の色を選ぶ。\t选择封面颜色。"))
                );
                println!("AGS CP932 slot restored, tagged caption and translation matched");
            }
            let (w, h) = (w as usize, h as usize);
            for scale in [1, 2] {
                let path = out.join(format!("frame-{scale}x.png"));
                let img = load_png(&path, w * scale, h * scale).unwrap();
                if old {
                    for alpha in [0, 4, 8, 12, 16] {
                        let value = |x: usize| {
                            img.get_pixel((x * scale) as u32, ((420 + alpha) * scale) as u32)[0]
                        };
                        let expected = (alpha * 255 / 16) as u8;
                        assert!(
                            value(32).abs_diff(expected) <= 8,
                            "scale={scale} alpha={alpha} got {}",
                            value(32)
                        );
                        assert!(value(33) >= 247);
                        assert_eq!(value(34), 0);
                    }
                }
                for (a, b) in [(72, 114), (135, 261), (336, 392)] {
                    let mut ink = 0;
                    let mut aa = 0;
                    for y in a * scale..b * scale {
                        for x in 0..w * scale {
                            let p = img.get_pixel(x as u32, y as u32)[0];
                            ink += usize::from(p > 0);
                            if scale == 2
                                && p != 0
                                && p != 255
                                && img.get_pixel((x ^ 1) as u32, y as u32)[0] != p
                            {
                                aa += 1
                            }
                        }
                    }
                    assert!(ink > 100, "no ink at {a}");
                    if scale == 2 {
                        assert!(aa > 50, "no HD edges at {a}");
                    }
                }
                if scale == 2 {
                    let native = load_png(&out.join(format!("{mode}-1x.png")), w, h).unwrap();
                    for i in 0..5 {
                        for y in 294..330 {
                            for x in 32 + i * 110..128 + i * 110 {
                                let pixel = native.get_pixel(x, y);
                                for dy in 0..2 {
                                    for dx in 0..2 {
                                        assert_eq!(
                                            img.get_pixel(x * 2 + dx, y * 2 + dy),
                                            pixel,
                                            "effect {i} at {x},{y}"
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
                if mode == "unicode" {
                    let base = load_png(
                        &out.join(format!("text-{scale}x.png")),
                        w * scale,
                        h * scale,
                    )
                    .unwrap();
                    if scale == 1 {
                        assert!(img == base)
                    } else {
                        let color = |x, y| img.get_pixel(x, y).0;
                        if profile.is_empty() {
                            let log =
                                std::fs::read_to_string(diag.with_file_name("captured_text.tsv"))
                                    .unwrap();
                            for (i, (context, result)) in [
                                ("first.box/first#0@2", "同意"),
                                ("first.box/first#0@6", "接受"),
                                ("second.box/second#0@2", "确认"),
                                ("second.box/second#0@6", "はい"),
                            ]
                            .iter()
                            .enumerate()
                            {
                                assert!(
                                    log.lines()
                                        .any(|l| l
                                            .ends_with(&format!("\t{context}\tはい\t{result}")))
                                );
                                let x = 64 + 288 * i as u32;
                                let crop = |image: &aoi_assets::hd::RgbaImage| {
                                    (210..266)
                                        .flat_map(|y| {
                                            (x..x + 240).map(move |u| *image.get_pixel(u, y))
                                        })
                                        .collect::<Vec<_>>()
                                };
                                assert_eq!(crop(&img) != crop(&base), i != 3);
                            }
                            println!(
                                "Same CP932 phrase: two entries, two PCs, three distinct translations, stale rejected, identical 1x"
                            );
                            let native = load_png(&out.join("unicode-1x.png"), w, h).unwrap();
                            let mut original_ink = false;
                            for y in 402..474 {
                                for x in 504..624 {
                                    original_ink |= native.get_pixel(x, y)[1] > 128;
                                    assert_eq!(
                                        color(2 * x, 2 * y)[..3],
                                        [128, 0, 0],
                                        "panel at {x},{y}"
                                    );
                                }
                            }
                            assert!(original_ink);
                        }
                        if !profile.is_empty() {
                            let log =
                                std::fs::read_to_string(diag.with_file_name("captured_text.tsv"))
                                    .unwrap();
                            let crop = |image: &aoi_assets::hd::RgbaImage, x: u32| {
                                (210..266)
                                    .flat_map(|y| (x..x + 240).map(move |u| *image.get_pixel(u, y)))
                                    .collect::<Vec<_>>()
                            };
                            for (x, entry, result) in [
                                (64, "north.box/hall.txt", "同意"),
                                (352, "south.box/gate.txt", "确认"),
                            ] {
                                let key = format!("{entry}{}", if old { "" } else { "#0" });
                                assert!(log.lines().any(|l| l.contains(&format!("\t{key}\t"))
                                    && l.ends_with(&format!("はい\t{result}"))));
                                assert!(crop(&img, x) != crop(&base, x));
                            }
                            assert!(crop(&img, 64) != crop(&img, 352));
                            println!(
                                "{profile} identical native frame, two contextual translations for the same glyph run"
                            );
                        }
                        // A width marker must never connect successive glyphs
                        // with a solid underline in the highlighted phrase.
                        for y in 16..110 {
                            assert!(
                                !(0..=960).any(
                                    |x| (x..x + 100).all(|u| color(u, y)[..3] == [255, 255, 0])
                                )
                            );
                        }
                        // Unrecognized markup retains the native 2x2 blocks.
                        let mut native_ink = false;
                        for y in 886..958 {
                            for x in 64..544 {
                                assert_eq!(color(x, y), color(x & !1, y & !1));
                                native_ink |= color(x, y)[0] > 0;
                            }
                        }
                        assert!(native_ink);
                        for rgb in [[255, 255, 0], [0, 255, 255], [0, 255, 0]] {
                            assert!((16..110).any(|y| (64..1216).any(|x| color(x, y)[..3] == rgb)));
                        }
                        assert!((522..640).any(|y| (64..1100).any(|x| color(x, y)[0] > 128)));
                        for y in [135, 163, 191, 340] {
                            let range = y * 2 * 2 * w * 4..(y + 28) * 2 * 2 * w * 4;
                            assert!(
                                img.as_raw()[range.clone()] != base.as_raw()[range],
                                "unchanged line {y}"
                            )
                        }
                    }
                }
                std::fs::rename(path, out.join(format!("{mode}-{scale}x.png"))).unwrap();
            }
        }
        println!(
            "AGS imports restored, Shift-JIS title, screen + Cell HD glyphs OK, {profile} three UTF-8 runs changed only at 2x"
        );
    }
}
