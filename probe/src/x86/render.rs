use super::{Cell, ordinal};
use aoi_assets::{Image, hd::*};
use std::{
    fs,
    mem::transmute,
    path::PathBuf,
    ptr::{null, null_mut},
    slice,
    time::Instant,
};
use windows_sys::Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::*};

const W: usize = 640;
const H: usize = 480;
type S = *mut u32;
type R = *const i32;

// Exercise the same size clamp and WM_PAINT refresh used by Dragon AGS
// without desktop input. A memory DC keeps the repaint pixel-testable.
struct Paint {
    screen: S,
    dc: HDC,
    refresh: extern "system" fn(S, HDC, R),
    paints: usize,
}

unsafe extern "system" fn ags_window(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    data: usize,
) -> LRESULT {
    unsafe {
        if msg == WM_WINDOWPOSCHANGING {
            let pos = &mut *(lp as *mut WINDOWPOS);
            if IsIconic(hwnd) == 0 {
                pos.cx = 640;
                pos.cy = 480;
            }
            return 0;
        }
        if msg == WM_PAINT && data != 0 {
            let mut ps = PAINTSTRUCT::default();
            BeginPaint(hwnd, &mut ps);
            let paint = &mut *(data as *mut Paint);
            if !paint.screen.is_null() {
                paint.paints += 1;
                (paint.refresh)(paint.screen, paint.dc, null());
            }
            EndPaint(hwnd, &ps);
            return 0;
        }
        windows_sys::Win32::UI::Shell::DefSubclassProc(hwnd, msg, wp, lp)
    }
}

fn packed(rgba: [u8; 4]) -> u32 {
    let [r, g, b, _] = rgba;
    u32::from_be_bytes([0, r, g, b])
}
fn read_native(s: S) -> Vec<u32> {
    unsafe {
        GdiFlush();
        let ptr = *s.add(0x80 / 4) as *const u32;
        let stride = *s.add(0x54 / 4) as usize;
        slice::from_raw_parts(ptr, stride * H)
            .chunks_exact(stride)
            .flat_map(|row| row[..W].iter().map(|p| p & 0xffffff))
            .collect()
    }
}

// The STATIC window is never shown or activated. Read back the actual blit
// into a second top-down DIB, independently of the proxy's frame dump.
pub unsafe fn verify(proxy: usize, ipf: usize, samples: Vec<(Vec<u8>, Image)>) {
    unsafe {
        let start: extern "system" fn(u32, HWND, i32, i32, i32, i32) -> S =
            transmute(ordinal(proxy, 3));
        let end: extern "system" fn(S) = transmute(ordinal(proxy, 4));
        let create_screen: extern "system" fn(HWND, i32, i32) -> S = transmute(ordinal(proxy, 5));
        let delete_screen: extern "system" fn(S) = transmute(ordinal(proxy, 6));
        let clear_batch: extern "system" fn(S) = transmute(ordinal(proxy, 12));
        let finish_batch: extern "system" fn(S) = transmute(ordinal(proxy, 14));
        let clear: extern "system" fn(S, R, u32) = transmute(ordinal(proxy, 17));
        let blend: extern "system" fn(S, i32, i32, R, i32) -> i32 = transmute(ordinal(proxy, 22));
        let built: extern "system" fn(S, i32, i32, S, R) -> i32 = transmute(ordinal(proxy, 26));
        let mask: extern "system" fn(S, i32) -> i32 = transmute(ordinal(proxy, 7));
        let clip: extern "system" fn(S, R) = transmute(ordinal(proxy, 11));
        let adjust: extern "system" fn(S, i32, i32, i32, i32, i32, i32) =
            transmute(ordinal(proxy, 15));
        let refresh: extern "system" fn(S, HDC, R) = transmute(ordinal(proxy, 16));
        let draw: extern "system" fn(S, i32, i32, &Cell, R, u32) -> i32 =
            transmute(ordinal(proxy, 18));
        let fx: extern "system" fn(S, i32, i32, &Cell, R, u32, i32, u32) -> i32 =
            transmute(ordinal(proxy, 19));
        let move_rect: extern "system" fn(S, i32, i32, R) -> i32 = transmute(ordinal(proxy, 20));
        let getdc: extern "system" fn(S) -> HDC = transmute(ordinal(proxy, 23));
        let delete: extern "system" fn(&mut Cell) = transmute(ordinal(proxy, 29));
        let read: extern "system" fn(*const u8, &mut Cell) -> i32 = transmute(ordinal(ipf, 6));
        let dir = PathBuf::from(std::env::var_os("MODERN_AOI_HD_DIR").unwrap());
        let out = PathBuf::from(std::env::var_os("MODERN_AOI_DUMP_DIR").unwrap());
        let mut cells = [[0; 10]; 3];
        let mut art = Vec::new();
        assert_eq!(samples.len(), 3);
        for ((data, img), cell) in samples.iter().zip(&mut cells) {
            fs::write("sample.iph", data).unwrap();
            assert_eq!(read(c"sample.iph".as_ptr().cast(), cell), 1);
            let path = dir.join(texture_name(img.width, img.height, &img.pixels));
            art.push(load_png(&path, img.width * 2, img.height * 2).unwrap());
        }
        SetProcessDPIAware();
        let class: Vec<_> = "STATIC\0".encode_utf16().collect();
        let mut monitor = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        assert_ne!(
            GetMonitorInfoW(
                MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY),
                &mut monitor
            ),
            0
        );
        let work = monitor.rcWork;
        let hwnd = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            class.as_ptr(),
            null(),
            WS_OVERLAPPEDWINDOW,
            work.right - 640,
            work.bottom - 480,
            640,
            480,
            null_mut(),
            null_mut(),
            null_mut(),
            null(),
        );
        assert!(!hwnd.is_null());
        let mut paint = Box::new(Paint {
            screen: null_mut(),
            dc: null_mut(),
            refresh,
            paints: 0,
        });
        assert_ne!(
            windows_sys::Win32::UI::Shell::SetWindowSubclass(
                hwnd,
                Some(ags_window),
                2,
                (&mut *paint as *mut Paint) as usize
            ),
            0
        );
        let s = start(0x43000000, hwnd, 0, 0, 1280, 960);
        assert!(!s.is_null());
        mask(s, 0);
        adjust(s, 0, 0, 640, 480, 0, 0);
        let mut rect = RECT::default();
        GetClientRect(hwnd, &mut rect);
        assert!(
            rect.right <= 1280
                && rect.bottom <= 960
                && (rect.right * 3 - rect.bottom * 4).abs() < 4
        );
        let mut outer = RECT::default();
        assert_ne!(GetWindowRect(hwnd, &mut outer), 0);
        println!(
            "outer ({},{})..({},{}) work ({},{})..({},{})",
            outer.left,
            outer.top,
            outer.right,
            outer.bottom,
            work.left,
            work.top,
            work.right,
            work.bottom
        );
        assert!(outer.left >= work.left && outer.top >= work.top);
        assert!(outer.right <= work.right);
        assert!(outer.bottom <= work.bottom);
        let raw_draw: extern "system" fn(S, i32, i32, *const Cell, R, u32) -> i32 =
            transmute(ordinal(proxy, 18));
        let raw_fx: extern "system" fn(S, i32, i32, *const Cell, R, u32, i32, u32) -> i32 =
            transmute(ordinal(proxy, 19));
        let mouse: extern "system" fn(S, *mut i32, *mut i32) -> i32 = transmute(ordinal(proxy, 63));
        assert_eq!(raw_draw(s, 0, 0, null(), null(), 0), 0);
        assert_eq!(raw_fx(s, 0, 0, null(), null(), 0, 16, 0), 0);
        let mut untouched = 42;
        assert_eq!(mouse(s, null_mut(), &mut untouched), 0);
        assert_eq!(mouse(s, &mut untouched, null_mut()), 0);
        assert_eq!(untouched, 42);
        println!("work-area clamp and null draw/mouse arguments OK");
        let dc = CreateCompatibleDC(null_mut());
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: 1280,
                biHeight: -960,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut ptr = null_mut();
        let bm = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut ptr, null_mut(), 0);
        assert!(!bm.is_null());
        let old = SelectObject(dc, bm);
        let output = || {
            GdiFlush();
            slice::from_raw_parts(ptr.cast::<u32>(), W * H * 4)
                .iter()
                .map(|p| p & 0xffffff)
                .collect::<Vec<_>>()
        };
        let [bg, portrait, tile] = &mut cells;
        let scene = || {
            assert_eq!(draw(s, 0, 0, bg, null(), bg[7]), 1);
            assert_eq!(
                fx(
                    s,
                    portrait[3] as i32,
                    portrait[4] as i32,
                    portrait,
                    null(),
                    portrait[7],
                    16,
                    0
                ),
                1
            );
        };
        scene();
        let old_key = tile[7];
        tile[7] = 0x2cc3; // RGB555 (11,6,3), a visible tile color
        let crop = [42, 70, 84, 140];
        clip(s, crop.as_ptr());
        assert_eq!(draw(s, 10, 15, tile, null(), tile[7] | 0x30000000), 1);
        clip(s, null());
        tile[7] = old_key;
        assert_eq!(draw(s, 526, 280, tile, null(), tile[7]), 1);
        let before = read_native(s);
        let textdc = getdc(s);
        SetTextColor(textdc, 0xffffff);
        SetBkMode(textdc, OPAQUE as i32);
        SetBkColor(textdc, 0x282018);
        let text = b"  SystemAoi   /   native GDI text   /   640 x 480  ";
        assert_ne!(
            ExtTextOutA(
                textdc,
                36,
                434,
                0,
                null(),
                text.as_ptr(),
                text.len() as u32,
                null()
            ),
            0
        );
        let reference = read_native(s);
        refresh(s, dc, null());
        let frame = output();
        let mut text_pixels = 0;
        let mut half = 0;
        let mut key_hits = 0;
        let mut detail = [0; 3];
        let mut white = 0;
        for y in 0..H * 2 {
            for x in 0..W * 2 {
                let i = (y / 2) * W + x / 2;
                let mut expected = packed(art[0].get_pixel(x as u32, y as u32).0);
                let mut layer = 0;
                let mut overlay = |k: usize, u: usize, v: usize, key: u16| {
                    let img = &samples[k].1;
                    let pixel = img.pixels[(v / 2) * img.width + u / 2];
                    if pixel & 0x7fff == key {
                        if key == 0x2cc3 {
                            key_hits += 1;
                        }
                        return;
                    }
                    layer = k;
                    let value = packed(art[k].get_pixel(u as u32, v as u32).0);
                    if pixel & 0x8000 == 0 {
                        expected = value
                    } else {
                        half += 1;
                        expected = ((expected & 0xfefefe) >> 1) + ((value & 0xfefefe) >> 1)
                    }
                };
                if (338..1060).contains(&x) {
                    overlay(1, x - 338, y, 0x3fef)
                }
                if (84..168).contains(&x) && (140..280).contains(&y) {
                    overlay(2, 167 - x, 279 - y, 0x2cc3)
                }
                if (1052..1272).contains(&x) && (560..880).contains(&y) {
                    overlay(2, x - 1052, y - 560, 0x3fef)
                }
                if reference[i] != before[i] {
                    text_pixels += 1;
                    expected = reference[i];
                    if expected == 0xffffff {
                        white += 1
                    }
                } else if expected != reference[i] {
                    detail[layer] += 1
                }
                assert_eq!(frame[y * W * 2 + x], expected, "at {x},{y} layer {layer}");
            }
        }
        assert!(
            detail.iter().all(|&n| n > 100)
                && text_pixels > 100
                && white > 0
                && half > 0
                && key_hits > 0
        );
        for (scale, pixels) in [(1, &reference), (2, &frame)] {
            let png = load_png(
                &out.join(format!("frame-{scale}x.png")),
                W * scale,
                H * scale,
            )
            .unwrap();
            assert!(png.pixels().map(|p| packed(p.0)).eq(pixels.iter().copied()));
        }
        println!(
            "1280x960 client, all subpixels match. HD differences {detail:?}, half {half}, changed-key skips {key_hits}, GDI {text_pixels} ({white} white)"
        );
        // Mirror the same offscreen storage and rectangle moves used by AGS.
        assert_eq!(draw(s, 640, 480, bg, null(), bg[7]), 1);
        assert_eq!(move_rect(s, 9, 7, [640, 480, 704, 512].as_ptr()), 1);
        refresh(s, dc, [9, 7, 73, 39].as_ptr());
        let moved = output();
        for y in 0..64 {
            for x in 0..128 {
                assert_eq!(
                    moved[(14 + y) * 1280 + 18 + x],
                    packed(art[0].get_pixel(x as u32, y as u32).0)
                );
            }
        }
        assert_eq!(moved[0], frame[0]);
        // Test a cropped, tinted DisplayScreen2 draw with keying disabled.
        assert_eq!(
            fx(
                s,
                5,
                8,
                tile,
                [3, 3, 15, 20].as_ptr(),
                0x80003fef,
                8,
                0x7c00
            ),
            1
        );
        refresh(s, dc, [5, 8, 17, 25].as_ptr());
        let tinted = output();
        let [r, g, b, _] = art[2].get_pixel(6, 6).0;
        assert_eq!(
            tinted[16 * 1280 + 10],
            u32::from_be_bytes([0, 127 + r.div_ceil(2), g / 2, b / 2])
        );
        println!("offscreen MoveScreen, partial refresh and tint OK");
        let aux = create_screen(null_mut(), 32, 32);
        assert!(!aux.is_null());
        clear(aux, null(), 0x03e0);
        clear_batch(s);
        assert_eq!(built(s, 60, 40, aux, [0, 0, 32, 32].as_ptr()), 1);
        assert!(*s.add(0x88 / 4) > 0);
        finish_batch(s);
        assert_eq!(*s.add(0x88 / 4), u32::MAX);
        mask(s, 0);
        delete_screen(aux);
        refresh(s, dc, null());
        assert_eq!(output()[80 * 1280 + 120], 0x00ff00);
        assert_eq!(blend(s, 20, 20, [60, 40, 92, 72].as_ptr(), 8), 1);
        refresh(s, dc, null());
        let native_blend = read_native(s)[20 * W + 20];
        assert_eq!(output()[40 * 1280 + 40], native_blend);
        println!("secondary Screen, ClearScreen, BuiltScreen, RefreshClipping and BlendScreen OK");
        let backdrop = create_screen(null_mut(), 640, 480);
        assert!(!backdrop.is_null());
        assert_eq!(draw(backdrop, 0, 0, bg, null(), bg[7]), 1);
        assert_eq!(built(s, 0, 0, backdrop, [0, 0, 640, 480].as_ptr()), 1);
        refresh(s, dc, null());
        assert!(
            output()
                .iter()
                .copied()
                .eq(art[0].pixels().map(|p| packed(p.0)))
        );
        // Different source and destination origins for a partial page copy.
        let patch = [101, 81, 164, 128];
        let restore = || {
            assert_eq!(built(s, 41, 51, backdrop, patch.as_ptr()), 1);
            refresh(s, dc, null());
            output()
        };
        assert_eq!(built(s, 0, 0, backdrop, null()), 0);
        clear(s, null(), 0);
        let restored = restore();
        let mut detailed = 0;
        for y in 0..960 {
            for x in 0..1280 {
                let expected = if (82..208).contains(&x) && (102..196).contains(&y) {
                    let p = packed(art[0].get_pixel(x + 120, y + 60).0);
                    detailed += usize::from(p != packed(art[0].get_pixel((x + 120) ^ 1, y + 60).0));
                    p
                } else {
                    0
                };
                assert_eq!(restored[(y * 1280 + x) as usize], expected);
            }
        }
        assert!(detailed > 100);
        clear(backdrop, null(), 0x03e0);
        assert_eq!(restore()[102 * 1280 + 82], 0x00ff00);
        assert_eq!(draw(backdrop, 0, 0, bg, null(), bg[7]), 1);
        assert!(restore() == restored);
        println!("partial BuiltScreen: {detailed} HD subpixels, redraw and fallback OK");
        delete_screen(backdrop);
        println!("BuiltScreen full background matches 2x pack");
        let first = bg[8] as *mut u16;
        let saved = *first;
        *first = 0x7c00;
        draw(s, 0, 0, bg, null(), bg[7]);
        refresh(s, dc, null());
        assert_eq!(&output()[..2], &[0xff0000; 2]);
        *first = saved;
        let mut ms = [0.0; 60];
        for elapsed in &mut ms {
            let begin = Instant::now();
            scene();
            refresh(s, dc, null());
            GdiFlush();
            *elapsed = begin.elapsed().as_secs_f64() * 1000.;
        }
        ms.sort_by(f64::total_cmp);
        println!(
            "60 warm frames including native ADM, HD background + portrait and GDI blit: mean {:.2} ms, p95 {:.2} ms, max {:.2} ms",
            ms.iter().sum::<f64>() / 60.,
            ms[56],
            ms[59]
        );
        paint.screen = s;
        paint.dc = dc;
        let expected = output();
        let left = GetSystemMetrics(SM_XVIRTUALSCREEN) - 2000;
        let flags = SWP_NOACTIVATE | SWP_NOZORDER;
        SetWindowPos(
            hwnd,
            null_mut(),
            left,
            0,
            960 + outer.right - outer.left - rect.right,
            720 + outer.bottom - outer.top - rect.bottom,
            flags,
        );
        GetClientRect(hwnd, &mut rect);
        assert_eq!((rect.right, rect.bottom), (960, 720));
        ShowWindow(hwnd, SW_SHOWMINNOACTIVE);
        assert_ne!(IsIconic(hwnd), 0);
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        assert_eq!(IsIconic(hwnd), 0);
        SetWindowPos(hwnd, null_mut(), left + 10, 10, 0, 0, flags | SWP_NOSIZE);
        GetClientRect(hwnd, &mut rect);
        assert_eq!((rect.right, rect.bottom), (960, 720));
        let previous = paint.paints;
        PatBlt(dc, 0, 0, 1280, 960, BLACKNESS);
        InvalidateRect(hwnd, null(), 0);
        SendMessageW(hwnd, WM_PAINT, 0, 0);
        assert!(paint.paints > previous);
        assert!(output() == expected);
        ShowWindow(hwnd, SW_HIDE);
        windows_sys::Win32::UI::Shell::RemoveWindowSubclass(hwnd, Some(ags_window), 2);
        println!(
            "{} DPI minimize, restore, move and WM_PAINT match",
            windows_sys::Win32::UI::HiDpi::GetDpiForWindow(hwnd)
        );
        let original = read_native(s);
        end(s);
        // A fresh root without the opt-in variable must produce stock pixels.
        std::env::remove_var("MODERN_AOI_HD_DIR");
        let vanilla = start(0x43000000, hwnd, 0, 0, 1280, 960);
        assert!(!vanilla.is_null());
        mask(vanilla, 0);
        adjust(vanilla, 0, 0, 640, 480, 0, 0);
        draw(vanilla, 0, 0, bg, null(), bg[7]);
        fx(vanilla, 169, 0, portrait, null(), portrait[7], 16, 0);
        refresh(vanilla, dc, null());
        let displayed = output();
        assert!(original == read_native(vanilla));
        for y in 0..H {
            assert!(original[y * W..y * W + W] == displayed[y * 2 * W..y * 2 * W + W]);
        }
        println!("1x opt-out and original DIB match");
        end(vanilla);
        SelectObject(dc, old);
        DeleteObject(bm);
        DeleteDC(dc);
        DestroyWindow(hwnd);
        for cell in &mut cells {
            delete(cell)
        }
    }
}
