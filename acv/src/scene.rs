use super::*;
#[derive(Clone, Copy)]
pub(super) struct Scene {
    pub hwnd: u32,
    pub size: [u32; 2],
    pub limit: [u32; 2],
}
impl Scene {
    pub(super) unsafe fn request(
        obj: Object,
        a: u32,
        k: u32,
        focus: u32,
        pp: *mut D3DPRESENT_PARAMETERS,
    ) -> Option<Self> {
        unsafe {
            if !hd() || pp.is_null() {
                return None;
            }
            let mut caps = D3DCAPS9::default();
            if diagnostics::hr(
                "GetDeviceCaps",
                invoke!(
                    obj,
                    IDirect3D9,
                    GetDeviceCaps,
                    a,
                    D3DDEVTYPE(k as _),
                    &mut caps
                ),
            ) < 0
            {
                return None;
            }
            Some(
                Self {
                    hwnd: focus,
                    size: [0; 2],
                    limit: [caps.MaxTextureWidth, caps.MaxTextureHeight],
                }
                .updated(pp),
            )
        }
    }
    pub(super) unsafe fn updated(mut self, pp: *mut D3DPRESENT_PARAMETERS) -> Self {
        unsafe {
            if !pp.is_null() {
                if (*pp).hDeviceWindow.0 as u32 != 0 {
                    self.hwnd = (*pp).hDeviceWindow.0 as u32
                }
                let mut r = RECT::default();
                GetClientRect(self.hwnd as _, &mut r);
                self.size = [(*pp).BackBufferWidth, (*pp).BackBufferHeight];
                for (v, d) in self.size.iter_mut().zip([r.right, r.bottom]) {
                    if *v == 0 {
                        *v = d.max(0) as u32
                    }
                }
            }
            self
        }
    }
}
pub(super) unsafe fn state(obj: Object) -> Option<Scene> {
    unsafe { *(*obj.cast::<Adapter>()).scene.lock().unwrap() }
}
pub(super) unsafe fn set_scene(obj: Object, s: Option<Scene>) {
    unsafe {
        *(*obj.cast::<Adapter>()).scene.lock().unwrap() = s;
        if let Some(s) = s {
            log(format_args!(
                "acv_2x_backbuffer\t{}x{}\tcaps={}x{}",
                s.size[0] * 2,
                s.size[1] * 2,
                s.limit[0],
                s.limit[1]
            ));
            window::attach(s.hwnd, s.size);
        }
    }
}
pub(super) unsafe fn negotiate(
    s: &mut Option<Scene>,
    pp: *mut D3DPRESENT_PARAMETERS,
    mut call: impl FnMut(*mut D3DPRESENT_PARAMETERS) -> i32,
) -> i32 {
    unsafe {
        if !pp.is_null() && crate::harness::headless() && crate::config::get().fast_present {
            (*pp).PresentationInterval = D3DPRESENT_INTERVAL_IMMEDIATE as u32;
        }
        if let Some(v) = s
            && !pp.is_null()
            && (*pp).Windowed.as_bool()
            && v.size
                .iter()
                .zip(v.limit)
                .all(|(&x, l)| x != 0 && x <= l / 2)
        {
            let mut p = *pp;
            p.BackBufferWidth = v.size[0] * 2;
            p.BackBufferHeight = v.size[1] * 2;
            let hr = call(&mut p);
            if hr >= 0 {
                [p.BackBufferWidth, p.BackBufferHeight] = v.size;
                *pp = p;
                return hr;
            }
            log(format_args!("acv_2x_failed\t{hr:x}"));
            // D3DERR_DEVICELOST is transient. Do not issue another reset
            // until the engine retries after TestCooperativeLevel.
            if device_lost(hr) {
                return hr;
            }
        }
        *s = None;
        call(pp)
    }
}
fn doubled(r: RECT) -> RECT {
    RECT {
        left: r.left.saturating_mul(2),
        top: r.top.saturating_mul(2),
        right: r.right.saturating_mul(2),
        bottom: r.bottom.saturating_mul(2),
    }
}
pub(super) unsafe fn record_output(
    obj: Object,
    pp: *const D3DPRESENT_PARAMETERS,
    focus: u32,
    scene: Option<Scene>,
) {
    if LOG.get().is_none() || pp.is_null() {
        return;
    }
    unsafe {
        let mut snapshot = (*obj.cast::<Adapter>()).presentation.lock().unwrap();
        let hwnd = match ((*pp).hDeviceWindow.0 as u32, focus) {
            (0, 0) => snapshot[0],
            (0, f) => f,
            (h, _) => h,
        };
        *snapshot = scene.map_or([hwnd, (*pp).BackBufferWidth, (*pp).BackBufferHeight], |s| {
            [s.hwnd, s.size[0] * 2, s.size[1] * 2]
        });
    }
}
pub(super) unsafe extern "system" fn present_frame(
    obj: Object,
    src: u32,
    dst: u32,
    hwnd: u32,
    dirty: u32,
) -> i32 {
    unsafe {
        let n = counters::present_calls
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_add(1);
        let capture =
            crate::harness::capture_requested().map(|id| (id, readback::snapshot_bgra(obj)));
        let hr = if let Some(s) = state(obj)
            && (hwnd == 0 || hwnd == s.hwnd)
        {
            let source = if src != 0 {
                doubled(*(src as *const RECT))
            } else {
                RECT {
                    left: 0,
                    top: 0,
                    right: s.size[0] as i32 * 2,
                    bottom: s.size[1] as i32 * 2,
                }
            };
            let logical = if dst != 0 {
                Some(*(dst as *const RECT))
            } else {
                None
            };
            let dest = window::present(s.hwnd, s.size, logical);
            if n <= 8 && LOG.get().is_some() {
                use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindowVisible};
                let mut client = RECT::default();
                GetClientRect(s.hwnd as _, &mut client);
                log(format_args!(
                    "rects\t{},{},{},{}\t{},{},{},{}\tn={n}\thwnd={:x}\tclient={}x{}\tbackbuffer={}x{}\tvisible={}\tminimized={}",
                    source.left,
                    source.top,
                    source.right,
                    source.bottom,
                    dest.left,
                    dest.top,
                    dest.right,
                    dest.bottom,
                    s.hwnd,
                    client.right,
                    client.bottom,
                    s.size[0] * 2,
                    s.size[1] * 2,
                    IsWindowVisible(s.hwnd as _),
                    IsIconic(s.hwnd as _)
                ))
            }
            readback::stage(obj, s);
            invoke!(
                obj,
                IDirect3DDevice9,
                Present,
                std::ptr::from_ref(&source).cast(),
                std::ptr::from_ref(&dest).cast(),
                HWND(hwnd as _),
                std::ptr::null()
            )
        } else {
            if n <= 8 && LOG.get().is_some() {
                use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindowVisible};
                let [device, w, h] = *(*obj.cast::<Adapter>()).presentation.lock().unwrap();
                let id = if hwnd != 0 { hwnd } else { device };
                let mut client = RECT::default();
                GetClientRect(id as _, &mut client);
                let viewport =
                    hooks::read::<4>(dst).unwrap_or([0, 0, client.right as _, client.bottom as _]);
                log(format_args!(
                    "rects\tn={n}\thwnd={id:x}\tclient={}x{}\tbackbuffer={w}x{h}\tviewport={viewport:?}\tvisible={}\tminimized={}",
                    client.right,
                    client.bottom,
                    IsWindowVisible(id as _),
                    IsIconic(id as _)
                ));
            }
            invoke!(
                obj,
                IDirect3DDevice9,
                Present,
                src as _,
                dst as _,
                HWND(hwnd as _),
                dirty as _
            )
        };
        if device_lost(hr) {
            crate::harness::lost()
        }
        if hr != 0 {
            readback::clear(obj);
            crate::harness::discard_frame();
        } else if crate::harness::enabled() {
            crate::harness::on_present(capture);
        }
        if n <= 8 || hr != 0 {
            log(format_args!(
                "Present\t{}\t{:x?}\t{hr:x}",
                n,
                [src, dst, hwnd, dirty]
            ))
        }
        hr
    }
}
pub(super) unsafe extern "system" fn viewport(obj: Object, p: *const D3DVIEWPORT9) -> i32 {
    unsafe {
        if !p.is_null() {
            let vp = *p;
            crate::harness::set_viewport(vp.X, vp.Y, vp.Width, vp.Height);
        }
        let mut v;
        let arg = if !p.is_null() && state(obj).is_some() {
            v = *p;
            for x in [&mut v.X, &mut v.Y, &mut v.Width, &mut v.Height] {
                *x = x.saturating_mul(2);
            }
            &v
        } else {
            p
        };
        diagnostics::hr(
            "SetViewport",
            invoke!(obj, IDirect3DDevice9, SetViewport, arg),
        )
    }
}
pub(super) unsafe extern "system" fn get_viewport(obj: Object, p: *mut D3DVIEWPORT9) -> i32 {
    unsafe {
        let hr = diagnostics::hr(
            "GetViewport",
            invoke!(obj, IDirect3DDevice9, GetViewport, p),
        );
        if hr >= 0 && !p.is_null() && state(obj).is_some() {
            let v = &mut *p;
            for x in [&mut v.X, &mut v.Y, &mut v.Width, &mut v.Height] {
                *x /= 2;
            }
        }
        hr
    }
}
pub(super) unsafe extern "system" fn scissor(obj: Object, p: *const RECT) -> i32 {
    unsafe {
        let v;
        let arg = if !p.is_null() && state(obj).is_some() {
            v = doubled(*p);
            &v
        } else {
            p
        };
        diagnostics::hr(
            "SetScissorRect",
            invoke!(obj, IDirect3DDevice9, SetScissorRect, arg.cast()),
        )
    }
}
// Offset the observed half-logical-pixel drift when replaying a rasterized frame.
// Compensate in clip space, independently of the POT texture and tile origin.
fn snapshot_projection(mut m: Matrix4x4, [w, h]: [u32; 2]) -> Matrix4x4 {
    for (x, y, t) in [
        (&mut m.M11, &mut m.M12, m.M14),
        (&mut m.M21, &mut m.M22, m.M24),
        (&mut m.M31, &mut m.M32, m.M34),
        (&mut m.M41, &mut m.M42, m.M44),
    ] {
        *x += t / w as f32;
        *y -= t / h as f32;
    }
    m
}

pub(super) unsafe fn draw_snapshot(obj: Object, draw: impl FnOnce() -> i32) -> i32 {
    unsafe {
        let Some(scene) = state(obj) else {
            return draw();
        };
        let set = |m: &Matrix4x4| invoke!(obj, IDirect3DDevice9, SetTransform, D3DTS_PROJECTION, m);
        let mut m = Matrix4x4::default();
        if scene.size.contains(&0)
            || diagnostics::hr(
                "snapshot.GetProjection",
                invoke!(
                    obj,
                    IDirect3DDevice9,
                    GetTransform,
                    D3DTS_PROJECTION,
                    &mut m
                ),
            ) < 0
        {
            return draw();
        }
        let adjusted = snapshot_projection(m, scene.size);
        if diagnostics::hr("snapshot.SetProjection", set(&adjusted)) < 0 {
            return draw();
        }
        let result = draw();
        diagnostics::hr("snapshot.RestoreProjection", set(&m));
        result
    }
}
// ACV's orthographic projection includes -0.5 logical pixels. Retain
// -0.5 physical pixels by adding one quarter of each logical basis.
fn projection(mut m: Matrix4x4) -> Matrix4x4 {
    if m.M11 > 0. && m.M22 < 0. && m.M44 == 1. {
        m.M41 += m.M11 * 0.25;
        m.M42 += m.M22 * 0.25
    }
    m
}
pub(super) unsafe extern "system" fn transform(
    obj: Object,
    k: D3DTRANSFORMSTATETYPE,
    p: *const Matrix4x4,
) -> i32 {
    unsafe {
        if !p.is_null() {
            crate::harness::set_transform(k.0 as u32, *p);
        }
        let adjusted;
        let arg = if k == D3DTS_PROJECTION && !p.is_null() && state(obj).is_some() {
            adjusted = projection(*p);
            &adjusted
        } else {
            p
        };
        diagnostics::hr(
            "SetTransform",
            invoke!(obj, IDirect3DDevice9, SetTransform, k, arg),
        )
    }
}
#[test]
fn snapshot_pixel_centers() {
    for [w, h] in [[1280, 720], [800, 600], [1920, 1080]] {
        let m = Matrix4x4 {
            M11: 2. / w as f32,
            M22: -2. / h as f32,
            M41: -1.,
            M42: 1.,
            M44: 1.,
            ..Default::default()
        };
        let corrected = snapshot_projection(m, [w, h]);
        for x in [0, 1, 1023, 1024, w - 1] {
            // The extra -0.5 logical displacement must cancel on either
            // side of the tile seam, without offsetting UVs in the POT.
            let vertex = x as f32 - 0.5;
            let projected = (corrected.M11 * vertex + corrected.M41 + 1.) * w as f32;
            assert!((projected - 2. * x as f32).abs() < 0.0005);
        }
        let projected = (1. - (corrected.M22 * (-0.5) + corrected.M42)) * h as f32;
        assert!(projected.abs() < 0.0005);
    }
}

#[test]
fn centers_and_caps() {
    unsafe {
        let m = Matrix4x4 {
            M11: 2. / 800.,
            M22: -2. / 600.,
            M41: -1. - 1. / 800.,
            M42: 1. + 1. / 600.,
            M44: 1.,
            ..Default::default()
        };
        let m = projection(m);
        for x in [0., 12., 799.] {
            assert!(((m.M11 * x + m.M41 + 1.) * 800. - (2. * x - 0.5)).abs() < 0.0002)
        }
        assert!(((1. - m.M42) * 600. + 0.5).abs() < 0.0002);
        let mut pp = D3DPRESENT_PARAMETERS {
            Windowed: BOOL(1),
            BackBufferWidth: 800,
            BackBufferHeight: 600,
            ..Default::default()
        };
        let mut s = Some(Scene {
            hwnd: 0,
            size: [800, 600],
            limit: [2048; 2],
        });
        assert_eq!(
            negotiate(&mut s, &mut pp, |p| {
                assert_eq!(((*p).BackBufferWidth, (*p).BackBufferHeight), (1600, 1200));
                0
            }),
            0
        );
        assert_eq!([pp.BackBufferWidth, pp.BackBufferHeight], [800, 600]);
        let mut tries = 0;
        let lost = D3DERR_DEVICELOST.0;
        assert_eq!(
            negotiate(&mut s, &mut pp, |_| {
                tries += 1;
                lost
            }),
            lost
        );
        assert_eq!(tries, 1);
        assert!(s.is_some());
        assert_eq!(
            negotiate(&mut s, &mut pp, |p| {
                assert_eq!((*p).BackBufferWidth, 1600);
                0
            }),
            0
        );
        s.as_mut().unwrap().limit = [1024; 2];
        negotiate(&mut s, &mut pp, |p| {
            assert_eq!((*p).BackBufferWidth, 800);
            0
        });
        assert!(s.is_none());
    }
}
