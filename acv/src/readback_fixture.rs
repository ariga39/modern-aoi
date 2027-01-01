//! A pitched 8x4 backbuffer. Each 2x2 block has a unique color.
use super::*;
use windows_sys::Win32::Graphics::Gdi::*;
static LIVE: AtomicU32 = AtomicU32::new(0);
static FAIL_LINEAR: AtomicU32 = AtomicU32::new(0);

unsafe extern "system" fn drop_surface(t: Object) -> u32 {
    LIVE.fetch_sub(1, Ordering::Relaxed);
    unsafe { free(t) }
}
unsafe extern "system" fn desc(_: Object, p: *mut [u32; 8]) -> i32 {
    unsafe { *p = [22, 1, 1, 0, 0, 0, 8, 4] }
    0
}
fn make(w: u32, h: u32) -> Object {
    static TABLE: OnceLock<Slots> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let mut v = fake_table();
        v[index!(IUnknown_Vtbl, Release)] = drop_surface as *const () as _;
        v[index!(IDirect3DSurface9_Vtbl, GetDesc)] = desc as *const () as _;
        v[index!(IDirect3DSurface9_Vtbl, LockRect)] = surface_map as *const () as _;
        v[index!(IDirect3DSurface9_Vtbl, UnlockRect)] = surface_unmap as *const () as _;
        v
    });
    let pitch = w * 4 + 4;
    LIVE.fetch_add(1, Ordering::Relaxed);
    Box::into_raw(Box::new(Fake {
        table: table.as_ptr(),
        pixels: vec![0; (pitch * h) as usize],
        pitch: pitch as i32,
    }))
    .cast()
}
unsafe extern "system" fn back(_: Object, _: u32, _: u32, _: u32, out: *mut Object) -> i32 {
    unsafe {
        *out = make(8, 4);
        let f = &mut *(*out).cast::<Fake>();
        for y in 0..4 {
            for x in 0..8 {
                let i = y * 36 + x * 4;
                f.pixels[i..i + 4].copy_from_slice(&[(x / 2 + y / 2 * 4 + 1) as u8, 20, 30, 0]);
            }
        }
    }
    0
}
unsafe extern "system" fn target(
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
    unsafe { *out = make(w, h) }
    0
}
unsafe extern "system" fn system(
    _: Object,
    w: u32,
    h: u32,
    _: u32,
    pool: u32,
    out: *mut Object,
    _: u32,
) -> i32 {
    if pool != 2 {
        return -1;
    }
    unsafe { *out = make(w, h) }
    0
}
unsafe extern "system" fn transfer(_: Object, a: Object, b: Object) -> i32 {
    unsafe {
        (*b.cast::<Fake>())
            .pixels
            .clone_from(&(*a.cast::<Fake>()).pixels)
    }
    0
}
unsafe extern "system" fn stretch(
    d: Object,
    a: Object,
    _: u32,
    b: Object,
    _: u32,
    filter: u32,
) -> i32 {
    if filter == 0 {
        return unsafe { transfer(d, a, b) };
    }
    if filter != 2 || FAIL_LINEAR.load(Ordering::Relaxed) != 0 {
        return -1;
    }
    unsafe {
        let from = &*a.cast::<Fake>();
        let to = &mut *b.cast::<Fake>();
        for y in 0..2 {
            for x in 0..4 {
                let i = y * 72 + x * 8;
                let j = y * 20 + x * 4;
                to.pixels[j..j + 4].copy_from_slice(&from.pixels[i..i + 4]);
            }
        }
    }
    0
}

static PROJECTION: Mutex<[f32; 16]> = Mutex::new([0.; 16]);
unsafe extern "system" fn get_projection(_: Object, k: u32, m: *mut [f32; 16]) -> i32 {
    if k != 3 {
        return -1;
    }
    unsafe { *m = *PROJECTION.lock().unwrap() }
    0
}
unsafe extern "system" fn set_projection(_: Object, k: u32, m: *const [f32; 16]) -> i32 {
    if k != 3 {
        return -1;
    }
    *PROJECTION.lock().unwrap() = unsafe { *m };
    0
}
unsafe extern "system" fn indexed(
    _: Object,
    _: u32,
    _: u32,
    _: u32,
    _: u32,
    _: u32,
    _: u32,
) -> i32 {
    let m = PROJECTION.lock().unwrap();
    // A half-logical-pixel sprite bias maps to one physical pixel on the 8x4 target.
    if (m[12], m[13]) == (-1., 1.) { 1 } else { 0 }
}
#[test]
fn viewport_roundtrip() {
    // The pack catalog and installed capture hook are process-wide.
    if std::env::var_os("ACV_VIEWPORT_FIXTURE").is_none() {
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "com::texture::gpu_fixture::readback_fixture::viewport_roundtrip",
            ])
            .env("ACV_VIEWPORT_FIXTURE", "1")
            .env_remove("MODERN_AOI_HD_DIR")
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        assert!(String::from_utf8_lossy(&result.stdout).contains("1 passed"));
        return;
    }
    unsafe {
        let mut vt = fake_table();
        vt[index!(IUnknown_Vtbl, Release)] = free as *const () as usize;
        vt[index!(IDirect3DDevice9_Vtbl, Reset)] = reset_fake as *const () as usize;
        vt[index!(IDirect3DDevice9_Vtbl, GetBackBuffer)] = back as *const () as usize;
        vt[index!(IDirect3DDevice9_Vtbl, CreateTexture)] = alloc as *const () as usize;
        vt[index!(IDirect3DDevice9_Vtbl, CreateRenderTarget)] = target as *const () as usize;
        vt[index!(IDirect3DDevice9_Vtbl, GetRenderTargetData)] = transfer as *const () as usize;
        vt[index!(IDirect3DDevice9_Vtbl, StretchRect)] = stretch as *const () as usize;
        vt[index!(IDirect3DDevice9_Vtbl, CreateOffscreenPlainSurface)] =
            system as *const () as usize;
        vt[index!(IDirect3DDevice9_Vtbl, SetTransform)] = set_projection as *const () as usize;
        vt[index!(IDirect3DDevice9_Vtbl, GetTransform)] = get_projection as *const () as usize;
        vt[index!(IDirect3DDevice9_Vtbl, DrawIndexedPrimitive)] = indexed as *const () as usize;
        vt[index!(IDirect3DDevice9_Vtbl, SetTexture)] = set as *const () as usize;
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
        let scene = Scene {
            hwnd: 0,
            size: [4, 2],
            limit: [4096; 2],
        };
        set_scene(dev, Some(scene));
        readback::ENABLED.store(true, Ordering::Relaxed);
        let mut original = [0.; 16];
        original[12] = -1.25;
        original[13] = 1.5;
        original[15] = 1.;
        *PROJECTION.lock().unwrap() = original;
        {
            let mut cache = (*dev.cast::<Adapter>()).cache.lock().unwrap();
            cache.limit = 64;
            cache.push((Key { w: 2, h: 2, crc: 1 }.into(), 2), empty_texture());
        }
        for fail in [0, 1, 0] {
            FAIL_LINEAR.store(fail, Ordering::Relaxed);
            readback::stage(dev, scene);
            let bmp = readback::capture().unwrap() as HBITMAP;
            let mut bm = BITMAP::default();
            assert_ne!(
                GetObjectW(
                    bmp,
                    size_of::<BITMAP>() as _,
                    (&mut bm as *mut BITMAP).cast()
                ),
                0
            );
            assert_eq!((bm.bmWidth, bm.bmHeight), (4, 2));
            let low = std::slice::from_raw_parts(bm.bmBits.cast::<u8>(), 32);
            for (i, pixel) in low.as_chunks::<4>().0.iter().enumerate() {
                assert_eq!(*pixel, [i as u8 + 1, 20, 30, 255])
            }
            // Mirror PgsvTd's 24-bit bottom-up GetDIBits conversion.
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            let mut info = BITMAPINFO::default();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = 4;
            info.bmiHeader.biHeight = 2;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 24;
            let mut bgr = [0u8; 24];
            assert_eq!(
                GetDIBits(
                    dc,
                    bmp,
                    0,
                    2,
                    bgr.as_mut_ptr().cast(),
                    &mut info,
                    DIB_RGB_COLORS
                ),
                2
            );
            DeleteDC(dc);
            let pixels = bgr
                .as_chunks::<12>()
                .0
                .iter()
                .rev()
                .flat_map(|row| {
                    row.as_chunks::<3>()
                        .0
                        .iter()
                        .flat_map(|&[b, g, r]| [b, g, r, 255])
                })
                .collect::<Vec<_>>();
            assert_eq!(pixels, low);
            let low = pixels.as_slice();
            let cell = [4, 2, 0, low.as_ptr() as u32];
            for x in [0, 2] {
                let rect = [x, 0, x + 2, 2];
                let mut t = std::ptr::null_mut();
                dispatch(cell.as_ptr() as _, rect.as_ptr() as _, || {
                    assert_eq!(create_texture(dev, 2, 2, 1, 0, 21, 1, &mut t, 0), 0);
                    let mut l = D3DLOCKED_RECT::default();
                    assert_eq!(lock(t, 0, &mut l, std::ptr::null(), 0), 0);
                    for y in 0..2 {
                        std::ptr::copy_nonoverlapping(
                            low.as_ptr().add(y * 16 + x as usize * 4),
                            (l.pBits as *mut u8).add(y * 12),
                            8,
                        );
                    }
                    assert_eq!(unlock(t, 0), 0);
                    1
                });
                assert_eq!(bind(dev, 0, t), 20);
                assert_eq!(DrawIndexedPrimitive(dev, 4, 0, 0, 4, 0, 2), 1);
                assert_eq!(*PROJECTION.lock().unwrap(), original);
                assert_eq!(bind(dev, 0, inner(t)), 12);
                assert_eq!(DrawIndexedPrimitive(dev, 4, 0, 0, 4, 0, 2), 0);
                let cache = (*dev.cast::<Adapter>()).cache.lock().unwrap();
                assert_eq!((cache.used, cache.entries.len()), (64, 1));
                assert_eq!(counters::hd_lru_evictions.load(Ordering::Relaxed), 0);
                assert!(cache.frames.len() <= 2);
                let (id, gpu) = cache.frames.front().unwrap().tiles.last().unwrap();
                assert_eq!(id.0.rect, rect);
                assert_eq!(id.0.key.crc, crc32fast::hash(low));
                let f = &*(gpu.as_raw() as *const Fake);
                assert_eq!(&f.pixels[72..76], &[x as u8 + 6, 20, 30, 255]);
                drop(cache);
                release(t);
            }
            DeleteObject(bmp);
            assert_eq!(LIVE.load(Ordering::Relaxed), 1);
        }
        let mut pp = [0; 14];
        pp[0] = 800;
        pp[1] = 600;
        pp[8] = 1;
        assert_eq!(reset(dev, pp.as_mut_ptr().cast()), 0);
        assert_eq!(LIVE.load(Ordering::Relaxed), 0);
        assert!(
            (*dev.cast::<Adapter>())
                .cache
                .lock()
                .unwrap()
                .frames
                .is_empty()
        );
        assert!(readback::capture().is_none());
        readback::stage(dev, scene);
        assert_eq!(release(dev), 0);
        assert_eq!(release(parent), 0);
        assert_eq!(LIVE.load(Ordering::Relaxed), 0);
        readback::ENABLED.store(false, Ordering::Relaxed);
    }
}
