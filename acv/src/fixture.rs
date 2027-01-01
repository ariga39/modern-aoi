//! Synthetic x86 stdcall and COM fixture. No graphics device or game is required.
use super::*;
use std::sync::atomic::{AtomicU32, Ordering};

unsafe extern "system" fn echo(a: u32, b: u32, c: u32, d: u32, e: u32, f: u32) -> u32 {
    a + b * 2 + c * 4 + d * 8 + e * 16 + f * 32
}
#[test]
fn dispatch() {
    ENTRY.set(Some(echo)).unwrap();
    for _ in 0..1024 {
        assert_eq!(unsafe { forward(1, 2, 3, 4, 5, 6) }, 321)
    }
}

static RELEASES: AtomicU32 = AtomicU32::new(0);
unsafe extern "system" fn drop_object(_: Object) -> u32 {
    RELEASES.fetch_add(1, Ordering::Relaxed);
    0
}
unsafe extern "system" fn present(_: Object, a: u32, b: u32, c: u32, d: u32) -> i32 {
    (a + b * 3 + c * 5 + d * 7) as i32
}
unsafe extern "system" fn count(_: Object) -> u32 {
    42
}
unsafe extern "system" fn create_device(
    factory: Object,
    adapter: u32,
    kind: u32,
    focus: u32,
    flags: u32,
    pp: *mut u32,
    out: *mut Object,
) -> i32 {
    if (adapter, kind, focus, flags) != (0, 1, 0, 0x20) {
        return -1;
    }
    unsafe {
        if (*pp, *pp.add(1)) != (800, 600) {
            return -2;
        }
        *pp.add(2) = 22;
        *out = factory.add(1);
    }
    0
}
unsafe extern "system" fn reset_device(_: Object, pp: *mut u32) -> i32 {
    unsafe { *pp.add(1) as i32 }
}

#[test]
fn lifetime_and_forwarding() {
    if std::env::var_os("ACV_DEVICE_FIXTURE").is_none() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("device.tsv");
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "com::fixture::lifetime_and_forwarding"])
            .env("ACV_DEVICE_FIXTURE", &path)
            .env_remove("MODERN_AOI_HD_DIR")
            .env_remove("MODERN_AOI_2X")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let rows = std::fs::read_to_string(path).unwrap();
        assert_eq!(rows.matches("rects\t").count(), 8);
        assert_eq!(rows.matches("Present\t").count(), 9);
        assert!(
            rows.contains("backbuffer=800x600")
                && rows.contains("minimized=")
                && rows.contains("visible=")
                && rows.contains("Reset\thr=0x00000258")
        );
        return;
    }
    diagnostics::start(
        File::options()
            .create(true)
            .append(true)
            .open(std::env::var_os("ACV_DEVICE_FIXTURE").unwrap())
            .unwrap(),
    );
    unsafe {
        let mut vt = fake_table();
        vt[index!(IUnknown_Vtbl, Release)] = drop_object as *const () as usize;
        vt[index!(IDirect3DDevice9_Vtbl, Present)] = present as *const () as usize;
        vt[index!(IDirect3DDevice9_Vtbl, GetAvailableTextureMem)] = count as *const () as usize;
        vt[index!(IDirect3DDevice9_Vtbl, Reset)] = reset_device as *const () as usize;
        let mut factory_table = fake_table();
        factory_table[index!(IUnknown_Vtbl, Release)] = drop_object as *const () as usize;
        factory_table[index!(IDirect3D9_Vtbl, CreateDevice)] = create_device as *const () as usize;
        let mut pair = [factory_table.as_ptr(), vt.as_ptr()];
        let factory = factory_proxy(pair.as_mut_ptr());
        let mut proxy = std::ptr::null_mut();
        let mut pp = [0u32; 14];
        pp[..2].copy_from_slice(&[800, 600]);
        pp[8] = 1;
        assert_eq!(
            device(factory, 0, 1, 0, 0x20, pp.as_mut_ptr().cast(), &mut proxy),
            0
        );
        assert_eq!(pp[..3], [800, 600, 22]);
        assert_eq!(reset(proxy, pp.as_mut_ptr().cast()), 600);
        let mut copy = std::ptr::null_mut();
        assert_eq!(query(proxy, &IDirect3DDevice9::IID, &mut copy), 0);
        assert_eq!(copy, proxy);
        assert_eq!(release(copy), 1);
        assert_eq!(query(factory, &IDirect3D9::IID, &mut copy), 0);
        assert_eq!(release(copy), 2);
        let unknown = IUnknown::IID;
        assert_eq!(query(proxy, &unknown, &mut copy), 0);
        assert_eq!(proxy, copy);
        assert_eq!(release(copy), 1);
        assert_eq!(query(proxy, &GUID::zeroed(), &mut copy), E_NOINTERFACE.0);
        assert!(copy.is_null());
        assert_eq!(get_parent(proxy, &mut copy), 0);
        assert_eq!(copy, factory);
        assert_eq!(release(copy), 2);
        assert_eq!(release(factory), 1);
        let raw = proxy.cast();
        let d = IDirect3DDevice9::from_raw_borrowed(&raw).unwrap();
        let draw = |a: u32, b: u32, c: u32, e: u32| {
            (d.vtable().Present)(raw, a as _, b as _, HWND(c as _), e as _).0
        };
        for _ in 0..60 {
            assert_eq!(draw(0, 0, 0, 0), 0);
        }
        assert_eq!(draw(1, 2, 3, 4), 50);
        assert_eq!(d.GetAvailableTextureMem(), 42);
        assert_eq!(release(proxy), 0);
        assert_eq!(RELEASES.load(Ordering::Relaxed), 2);
    }
}
