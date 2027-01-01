//! The fake device owns a pitched, CPU-visible texture for each creation.
use super::*;
#[path = "readback_fixture.rs"]
mod readback_fixture;
#[repr(C)]
struct Fake {
    table: *const usize,
    pixels: Vec<u8>,
    pitch: i32,
}
thread_local! {
    pub(super) static FREED: Cell<usize> = const { Cell::new(0) };
}
unsafe extern "system" fn free(t: Object) -> u32 {
    FREED.set(FREED.get() + 1);
    unsafe {
        drop(Box::from_raw(t.cast::<Fake>()));
    }
    0
}
unsafe extern "system" fn map(
    t: Object,
    _: u32,
    p: *mut D3DLOCKED_RECT,
    _: *const RECT,
    _: u32,
) -> i32 {
    unsafe {
        let f = &mut *t.cast::<Fake>();
        *p = D3DLOCKED_RECT {
            Pitch: f.pitch,
            pBits: f.pixels.as_mut_ptr().cast(),
        };
    }
    0
}
unsafe extern "system" fn unmap(_: Object, _: u32) -> i32 {
    0
}
unsafe extern "system" fn surface_get(t: Object, _: u32, out: *mut Object) -> i32 {
    static V: OnceLock<Slots> = OnceLock::new();
    let table = V.get_or_init(|| {
        let mut v = fake_table();
        v[index!(IUnknown_Vtbl, Release)] = free as *const () as usize;
        v[index!(IDirect3DSurface9_Vtbl, LockRect)] = surface_map as *const () as usize;
        v[index!(IDirect3DSurface9_Vtbl, UnlockRect)] = surface_unmap as *const () as usize;
        v
    });
    unsafe {
        let original = &*t.cast::<Fake>();
        *out = Box::into_raw(Box::new(Fake {
            table: table.as_ptr(),
            pixels: original.pixels.clone(),
            pitch: original.pitch,
        }))
        .cast()
    }
    0
}
unsafe extern "system" fn surface_map(
    t: Object,
    p: *mut D3DLOCKED_RECT,
    r: *const RECT,
    flags: u32,
) -> i32 {
    unsafe { map(t, 0, p, r, flags) }
}
unsafe extern "system" fn surface_unmap(_: Object) -> i32 {
    0
}
unsafe extern "system" fn alloc(
    _: Object,
    w: u32,
    h: u32,
    _: u32,
    _: u32,
    _: u32,
    _: u32,
    out: *mut Object,
    _: u32,
) -> i32 {
    static VT: OnceLock<Slots> = OnceLock::new();
    let table = VT.get_or_init(|| {
        let mut t = fake_table();
        t[index!(IUnknown_Vtbl, Release)] = free as *const () as usize;
        t[index!(IDirect3DTexture9_Vtbl, GetSurfaceLevel)] = surface_get as *const () as usize;
        t[index!(IDirect3DTexture9_Vtbl, LockRect)] = map as *const () as usize;
        t[index!(IDirect3DTexture9_Vtbl, UnlockRect)] = unmap as *const () as usize;
        t
    });
    let pitch = w * 4 + 4;
    unsafe {
        *out = Box::into_raw(Box::new(Fake {
            table: table.as_ptr(),
            pitch: pitch as _,
            pixels: vec![0; (pitch * h) as usize],
        }))
        .cast()
    }
    0
}
unsafe extern "system" fn set(_: Object, _: u32, t: Object) -> i32 {
    unsafe {
        let f = &*t.cast::<Fake>();
        if f.pitch == 36 && f.pixels[..4] != [3, 2, 1, 117] {
            return -1;
        }
        f.pitch
    }
}
unsafe extern "system" fn vp(_: Object, p: *const [u32; 6]) -> i32 {
    unsafe {
        if (*p) == [4, 6, 1600, 1200, 0, 1f32.to_bits()] {
            0
        } else {
            -1
        }
    }
}
unsafe extern "system" fn get(_: Object, p: *mut [u32; 6]) -> i32 {
    unsafe { *p = [4, 6, 1600, 1200, 0, 1f32.to_bits()] }
    0
}
unsafe extern "system" fn reset_fake(_: Object, p: *mut u32) -> i32 {
    unsafe {
        if (*p, *p.add(1)) == (1600, 1200) {
            0
        } else {
            -1
        }
    }
}
#[test]
fn native_upload_and_rewrite() {
    unsafe {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let pixels = [9u8, 8, 7, 6].repeat(6);
        let k = Key {
            w: 3,
            h: 2,
            crc: crc32fast::hash(&pixels),
        };
        let name = k.file();
        std::fs::write(
            root.join("manifest.tsv"),
            format!(
                "header\nev\ta.agf\t3\t2\t0\t0\t3\t2\tnone\tev/a.agf\t2\t{:08x}\ttrue\t\t{name}\n",
                k.crc
            ),
        )
        .unwrap();
        let mut img = image::RgbaImage::from_pixel(6, 4, image::Rgba([1, 2, 3, 117]));
        img.put_pixel(2, 0, image::Rgba([9, 8, 7, 117]));
        img.save(root.join(name)).unwrap();
        assert!(PACK.set(Pack::load(root.into())).is_ok());
        let mut vt = fake_table();
        vt[index!(IUnknown_Vtbl, Release)] = free as *const () as usize;
        vt[index!(IDirect3DDevice9_Vtbl, Reset)] = reset_fake as *const () as usize;
        vt[index!(IDirect3DDevice9_Vtbl, CreateTexture)] = alloc as *const () as usize;
        vt[index!(IDirect3DDevice9_Vtbl, SetTexture)] = set as *const () as usize;
        vt[index!(IDirect3DDevice9_Vtbl, SetViewport)] = vp as *const () as usize;
        vt[index!(IDirect3DDevice9_Vtbl, GetViewport)] = get as *const () as usize;
        let native = || {
            Box::into_raw(Box::new(Fake {
                table: vt.as_ptr(),
                pixels: vec![],
                pitch: 0,
            }))
            .cast()
        };
        let parent = factory_proxy(native());
        let dev = attach(native(), parent);
        set_scene(
            dev,
            Some(Scene {
                hwnd: 0,
                size: [800, 600],
                limit: [4096; 2],
            }),
        );
        let mut p = [0; 14];
        p[0] = 800;
        p[1] = 600;
        p[8] = 1;
        assert_eq!(reset(dev, p.as_mut_ptr().cast()), 0);
        let mut v = D3DVIEWPORT9 {
            X: 2,
            Y: 3,
            Width: 800,
            Height: 600,
            MinZ: 0.,
            MaxZ: 1.,
        };
        assert_eq!(viewport(dev, &v), 0);
        assert_eq!(get_viewport(dev, &mut v), 0);
        assert_eq!([v.X, v.Y, v.Width, v.Height], [2, 3, 800, 600]);
        let mut t = std::ptr::null_mut();
        hooks::scoped(Some("EV\\A.AGF".into()), || {
            scope(3, 2, || {
                create_texture(dev, 4, 4, 1, 0, 21, 1, &mut t, 0) as u32
            })
        });
        let mut l = D3DLOCKED_RECT::default();
        for expected in [36, 20] {
            assert_eq!(lock(t, 0, &mut l, std::ptr::null(), 0), 0);
            for y in 0..2 {
                std::ptr::copy_nonoverlapping(
                    pixels.as_ptr().add(y * 12),
                    (l.pBits as *mut u8).add(y * 20),
                    12,
                )
            }
            assert_eq!(unlock(t, 0), 0);
            assert_eq!(bind(dev, 0, t), expected);
        }
        assert_eq!(release(t), 0);
        requested("A.AGF");
        assert_eq!(create_texture(dev, 4, 4, 1, 0, 21, 1, &mut t, 0), 0);
        let mut s = std::ptr::null_mut();
        assert_eq!(surface(t, 0, &mut s), 0);
        assert_eq!(map_surface(s, &mut l, std::ptr::null(), 0), 0);
        for y in 0..2 {
            std::ptr::copy_nonoverlapping(
                pixels.as_ptr().add(y * 12),
                (l.pBits as *mut u8).add(y * 20),
                12,
            )
        }
        assert_eq!(unmap_surface(s), 0);
        assert_eq!(bind(dev, 0, t), 36);
        assert_eq!(map_surface(s, &mut l, std::ptr::null(), 0), 0);
        assert_eq!(unmap_surface(s), 0);
        assert_eq!(bind(dev, 0, t), 20);
        assert_eq!(release(t), 1);
        assert_eq!(release(s), 0);
        let cell = [3u32, 2, u32::MAX, pixels.as_ptr() as u32];
        for x in [0u32, 1, 0] {
            let rect = [x, 0, x + 2, 2];
            dispatch(cell.as_ptr() as _, rect.as_ptr() as _, || {
                assert_eq!(create_texture(dev, 2, 2, 1, 0, 21, 1, &mut t, 0), 0);
                assert_eq!(surface(t, 0, &mut s), 0);
                assert_eq!(map_surface(s, &mut l, std::ptr::null(), 0), 0);
                for y in 0..2 {
                    std::ptr::copy_nonoverlapping(
                        pixels.as_ptr().add(y * 12 + x as usize * 4),
                        (l.pBits as *mut u8).add(y * 12),
                        8,
                    );
                }
                assert_eq!(unmap_surface(s), 0);
                1
            });
            assert_eq!(bind(dev, 0, t), 20);
            let cache = (*dev.cast::<Adapter>()).cache.lock().unwrap();
            let (id, gpu) = cache.entries.iter().next().unwrap();
            assert_eq!(id.0.rect, rect);
            let fake = &*(gpu.as_raw() as *const Fake);
            assert_eq!(
                &fake.pixels[..4],
                if x == 0 {
                    &[3, 2, 1, 117]
                } else {
                    &[7, 8, 9, 117]
                }
            );
            drop(cache);
            assert_eq!(release(t), 1);
            assert_eq!(release(s), 0);
        }
        dialogue_tiles(dev);
        assert_eq!(release(dev), 0);
        assert_eq!(release(parent), 0);
    }
}

#[test]
#[ignore = "Requires MODERN_AOI_ACV_GPU_CASES and MODERN_AOI_GAMES_ROOT"]
fn replay_anchor_uploads() {
    let games = PathBuf::from(std::env::var_os("MODERN_AOI_GAMES_ROOT").unwrap());
    let packs = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../packs");
    let cases =
        std::env::var("MODERN_AOI_ACV_GPU_CASES").expect("Set semicolon-separated game=pack pairs");
    for pair in cases.split(';') {
        let (game, folder) = pair.split_once('=').expect("Expected game=pack");
        let (game, folder) = (game.trim(), folder.trim());
        assert!(!game.is_empty() && !folder.is_empty() && !folder.contains('='));
        let pack = Pack::load(packs.join(folder)).unwrap();
        let mut count = 0;
        let mut pixels = 0u64;
        aoi_assets::agf::visit(&games.join(game), |group, name, _, mut image, base| {
            if let Some(base) = base {
                image.synthesize(base)?;
            }
            let path = format!("{group}/{name}");
            let key = pack.paths[&path];
            let side = key.w.max(key.h).next_power_of_two();
            let mut u = Upload {
                side,
                source: Some(path.clone()),
                size: Some((image.width as _, image.height as _)),
                locked: None,
                written: false,
                key: None,
                rgba: None,
                detail: None,
                meta: None,
            };
            let l = D3DLOCKED_RECT {
                Pitch: (image.width * 4) as i32,
                pBits: image.bgra.as_ptr().cast_mut().cast(),
            };
            assert_eq!(unsafe { u.identify(&pack, l) }, Some(key));
            if matches!(
                path.as_str(),
                "chip/logoani.agf" | "chipb/stk_g00.agf" | "ev/bg002a0.agf"
            ) {
                let cell = [key.w, key.h, u32::MAX, l.pBits as u32];
                let mut tiles = 0;
                let step = if key.w == 24 { 64 } else { 1024 };
                for x in (0..key.w).step_by(step as usize) {
                    for y in (0..key.h).step_by(step as usize) {
                        let rect = [x, y, key.w.min(x + step), key.h.min(y + step)];
                        u.side = (rect[2] - x).max(rect[3] - y).next_power_of_two();
                        let native = D3DLOCKED_RECT {
                            pBits: l.pBits.wrapping_byte_add(((y * key.w + x) * 4) as usize),
                            ..l
                        };
                        assert_eq!(
                            unsafe { u.tile(&pack, native, cell, rect) },
                            Some(Region {
                                key,
                                rect,
                                frame: None,
                                text: None
                            })
                        );
                        image.bgra[0] ^= 1;
                        assert!(unsafe { u.tile(&pack, native, cell, rect) }.is_none());
                        image.bgra[0] ^= 1;
                        tiles += 1;
                    }
                }
                println!("{path}: {tiles} simulated source rectangles verified");
                u.side = side;
            }
            image.bgra[0] ^= 1;
            assert!(unsafe { u.identify(&pack, l) }.is_none());
            image.bgra[0] ^= 1;
            u.source = None;
            assert_eq!(unsafe { u.identify(&pack, l) }, Some(key));
            u.size = None;
            pack.requests
                .lock()
                .unwrap()
                .push_back((format!("{group}/{name}"), key));
            assert_eq!(unsafe { u.identify(&pack, l) }, Some(key));
            pack.requests.lock().unwrap().clear();
            count += 1;
            pixels += (image.width * image.height) as u64;
            Ok(())
        })
        .unwrap();
        assert_eq!(count, pack.paths.len());
        println!(
            "{game}: {count} paths, {pixels} BGRA pixels, stale rejected, CRC fallback and deferred path matched"
        );
    }
}

// Split inside the third glyph and compare both pitched surfaces with
// the corresponding crop of the uninterrupted vector raster.
unsafe fn dialogue_tiles(dev: Object) {
    use crate::counters::{hd_text_binds, hd_text_uploads};
    let pixels = dialogue::sample("师傅今天", 30, 120);
    let cell = [120u32, 30, 0, pixels.as_ptr() as u32];
    for (enabled, tag, expected) in [
        (false, "[f9S30e0u]", 0),
        (true, "[rs5c7e0]", 2),
        (true, "[s4e0]", 2),
        (false, "[s4r30]", 0),
        (true, "[s4r31]", 2),
        (true, "[s4r30]", 2),
        (true, "[s4r32]", 2),
        (true, "[s4c7e0r30]", 2),
        (true, "[f9S30e0u]", 2),
    ] {
        let uploads = hd_text_uploads.load(Ordering::Relaxed);
        let binds = hd_text_binds.load(Ordering::Relaxed);
        dialogue::scope(enabled, false, &format!("{tag}师傅今天"), || unsafe {
            for ch in "师傅今天".chars() {
                dialogue::observe(ch as u32, 0)
            }
            let reference = dialogue::raster(&pixels, 120, 30);
            assert_eq!(reference.is_ok(), expected > 0);
            for (x, end) in [(0u32, 64u32), (64, 120)] {
                let rect = [x, 0, end, 30];
                let mut t = std::ptr::null_mut();
                let mut s = std::ptr::null_mut();
                dispatch(cell.as_ptr() as _, rect.as_ptr() as _, || {
                    let mut l = D3DLOCKED_RECT::default();
                    assert_eq!(create_texture(dev, 64, 64, 1, 0, 21, 1, &mut t, 0), 0);
                    assert_eq!(surface(t, 0, &mut s), 0);
                    assert_eq!(map_surface(s, &mut l, std::ptr::null(), 0), 0);
                    for y in 0..30 {
                        std::ptr::copy_nonoverlapping(
                            pixels.as_ptr().add((y * 120 + x as usize) * 4),
                            (l.pBits as *mut u8).add(y * l.Pitch as usize),
                            (end - x) as usize * 4,
                        );
                    }
                    assert_eq!(unmap_surface(s), 0);
                    1
                });
                assert_eq!(bind(dev, 0, t), if expected > 0 { 516 } else { 260 });
                if let Ok(ref rgba) = reference {
                    let cache = (*dev.cast::<Adapter>()).cache.lock().unwrap();
                    let fake = &*(cache.entries.iter().next().unwrap().1.as_raw() as *const Fake);
                    for y in 0..60 {
                        for j in x * 2..end * 2 {
                            let a = (y * 240 + j as usize) * 4;
                            let b = y * 516 + (j - x * 2) as usize * 4;
                            assert_eq!(
                                &fake.pixels[b..b + 4],
                                &[rgba[a + 2], rgba[a + 1], rgba[a], rgba[a + 3]]
                            );
                        }
                    }
                }
                assert_eq!(release(t), 1);
                assert_eq!(release(s), 0);
            }
        });
        assert_eq!(hd_text_uploads.load(Ordering::Relaxed) - uploads, expected);
        assert_eq!(hd_text_binds.load(Ordering::Relaxed) - binds, expected);
    }
}

pub(super) fn empty_texture() -> IDirect3DTexture9 {
    unsafe {
        let mut t = std::ptr::null_mut();
        assert_eq!(alloc(std::ptr::null_mut(), 1, 1, 1, 0, 21, 1, &mut t, 0), 0);
        IDirect3DTexture9::from_raw(t.cast())
    }
}

#[test]
fn manifest_only_upload() {
    let tmp = tempfile::tempdir().unwrap();
    let pixels = [9u8, 8, 7, 6].repeat(6);
    let k = Key {
        w: 3,
        h: 2,
        crc: crc32fast::hash(&pixels),
    };
    if std::env::var_os("ACV_METADATA_FIXTURE").is_none() {
        std::fs::write(
            tmp.path().join("manifest.tsv"),
            format!(
                "header\nev\ta.agf\t3\t2\t0\t0\t3\t2\tnone\tev/a.agf\t2\t{:08x}\ttrue\t\t{}\n",
                k.crc,
                k.file()
            ),
        )
        .unwrap();
        let map = tmp.path().join("map.tsv");
        std::fs::write(&map, "context\tsource\ttarget\nui\tInput\tOutput\n").unwrap();
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .env("MODERN_AOI_TEXT_MAP", map)
            .args(["--exact", "com::texture::gpu_fixture::manifest_only_upload"])
            .env("ACV_METADATA_FIXTURE", "1")
            .env("MODERN_AOI_HD_DIR", tmp.path())
            .env("MODERN_AOI_HARNESS", "127.0.0.1:0")
            .env("MODERN_AOI_2X", "0")
            .output()
            .unwrap();
        assert!(
            result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed"),
            "{result:?}"
        );
        return;
    }
    assert!(!hd());
    assert!(crate::text::face().is_some());
    let translated =
        crate::text::replacement("Input", &crate::script::Context::Entry("ui".into())).unwrap();
    assert_eq!(
        unsafe { std::slice::from_raw_parts(translated as *const u16, 6) },
        "Output".encode_utf16().collect::<Vec<_>>()
    );
    unsafe {
        let mut vt = fake_table();
        vt[index!(IUnknown_Vtbl, Release)] = free as *const () as usize;
        vt[index!(IDirect3DDevice9_Vtbl, CreateTexture)] = alloc as *const () as usize;
        vt[index!(IDirect3DDevice9_Vtbl, SetTexture)] = set as *const () as usize;
        let native = Box::into_raw(Box::new(Fake {
            table: vt.as_ptr(),
            pixels: vec![],
            pitch: 0,
        }))
        .cast();
        let dev = attach(native, std::ptr::null_mut());
        let mut t = std::ptr::null_mut();
        requested("a.agf");
        scope(3, 2, || {
            create_texture(dev, 4, 4, 1, 0, 21, 1, &mut t, 0) as u32
        });
        let mut l = D3DLOCKED_RECT::default();
        assert_eq!(lock(t, 0, &mut l, std::ptr::null(), 0), 0);
        for y in 0..2 {
            std::ptr::copy_nonoverlapping(
                pixels.as_ptr().add(y * 12),
                (l.pBits as *mut u8).add(y * 20),
                12,
            );
        }
        assert_eq!(unlock(t, 0), 0);
        assert_eq!(bind(dev, 0, t), 20);
        {
            let u = (*t.cast::<Adapter>())
                .image
                .as_ref()
                .unwrap()
                .lock()
                .unwrap();
            assert!(u.key.is_none() && u.rgba.is_none());
            assert!(
                matches!(&u.meta,Some(crate::harness::TexMeta::Asset{path:Some(path),crc,size:[3,2],tile:[0,0,3,2]}) if path=="ev/a.agf" && *crc==k.crc)
            );
            let cache = (*dev.cast::<Adapter>()).cache.lock().unwrap();
            assert!(cache.entries.is_empty() && cache.frames.is_empty() && cache.used == 0);
        }
        assert_eq!(release(t), 0);
        assert_eq!(release(dev), 0);
    }
}

#[test]
fn loss_and_recovery() {
    use crate::harness::{dispatch_line, pending_capture};
    if std::env::var_os("ACV_LOSS_FIXTURE").is_none() {
        assert!(
            std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "com::texture::gpu_fixture::loss_and_recovery"])
                .env("ACV_LOSS_FIXTURE", "1")
                .env("MODERN_AOI_HARNESS", "127.0.0.1:0")
                .status()
                .unwrap()
                .success()
        );
        return;
    }
    unsafe extern "system" fn present(t: Object, _: u32, _: u32, _: u32, _: u32) -> i32 {
        unsafe { std::mem::replace(&mut (*t.cast::<Fake>()).pitch, 0) }
    }
    unsafe extern "system" fn test(_: Object) -> i32 {
        0x88760869u32 as i32
    }
    unsafe {
        let mut vt = fake_table();
        vt[index!(IUnknown_Vtbl, Release)] = free as *const () as usize;
        vt[index!(IDirect3DDevice9_Vtbl, Present)] = present as *const () as usize;
        vt[index!(IDirect3DDevice9_Vtbl, TestCooperativeLevel)] = test as *const () as usize;
        vt[index!(IDirect3DDevice9_Vtbl, Reset)] = reset_fake as *const () as usize;
        let native = || {
            Box::into_raw(Box::new(Fake {
                table: vt.as_ptr(),
                pixels: vec![],
                pitch: D3DERR_DEVICELOST.0,
            }))
            .cast()
        };
        let parent = factory_proxy(native());
        let dev = attach(native(), parent);
        let request = std::thread::spawn(|| {
            dispatch_line(r#"{"cmd":"screenshot","path":"unused.png","mask_art":true}"#)
        });
        let start = std::time::Instant::now();
        while !pending_capture() {
            assert!(start.elapsed().as_secs() < 2);
            std::thread::yield_now()
        }
        assert_eq!(present_frame(dev, 0, 0, 0, 0), D3DERR_DEVICELOST.0);
        assert!(request.join().unwrap().contains("device_lost"));
        assert!(start.elapsed().as_secs() < 2);
        assert_eq!(cooperative(dev), 0x88760869u32 as i32);
        let status = || dispatch_line(r#"{"cmd":"status"}"#);
        assert!(status().contains(r#""frame":0"#));
        assert!(status().contains(r#""device_lost":true"#));
        let mut pp = D3DPRESENT_PARAMETERS {
            BackBufferWidth: 1600,
            BackBufferHeight: 1200,
            ..Default::default()
        };
        assert_eq!(reset(dev, &mut pp), 0);
        assert!(status().contains(r#""device_lost":true"#));
        assert_eq!(present_frame(dev, 0, 0, 0, 0), 0);
        assert!(status().contains(r#""frame":1"#));
        assert!(status().contains(r#""device_lost":false"#));
        release(dev);
        release(parent);
    }
}
