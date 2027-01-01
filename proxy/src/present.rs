use crate::canvas::{Canvas, Rect, Screen};
use aoi_assets::hd;
use std::ptr::null_mut;
use windows_sys::Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::*};

use crate::{d3d11::Renderer, diag};

#[derive(Debug, Eq, PartialEq, Clone, Copy)]
pub struct Viewport {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
impl Viewport {
    pub fn fit(width: i32, height: i32) -> Self {
        let w = width.min(height * 4 / 3).max(1);
        let h = height.min(width * 3 / 4).max(1);
        Self {
            x: (width - w) / 2,
            y: (height - h) / 2,
            w,
            h,
        }
    }
    // Use the actual far edges: an odd remainder may be entirely on
    // the right or bottom. No clear may touch the frame awaiting upload.
    fn bars(self, (w, h): (u32, u32)) -> [Rect; 4] {
        let (w, h) = (w as i32, h as i32);
        let right = self.x + self.w;
        let bottom = self.y + self.h;
        [
            Rect::new(0, 0, self.x, h),
            Rect::new(right, 0, w - right, h),
            Rect::new(self.x, 0, self.w, self.y),
            Rect::new(self.x, bottom, self.w, h - bottom),
        ]
    }
    unsafe fn clear_bars(self, dc: HDC, size: (u32, u32)) {
        for r in self.bars(size) {
            if !r.empty() {
                unsafe {
                    PatBlt(dc, r.l, r.t, r.r - r.l, r.b - r.t, BLACKNESS);
                }
            }
        }
    }
    pub fn client(hwnd: HWND) -> Option<(Self, (u32, u32))> {
        let mut r = RECT::default();
        unsafe {
            GetClientRect(hwnd, &mut r);
        }
        (r.right > 0 && r.bottom > 0)
            .then(|| (Self::fit(r.right, r.bottom), (r.right as _, r.bottom as _)))
    }
}
#[test]
fn letterbox() {
    for (w, h, x, y) in [
        (1920, 1080, 240, 0),
        (3840, 2160, 480, 0),
        (960, 720, 0, 0),
        (800, 800, 0, 100),
    ] {
        assert_eq!(
            Viewport::fit(w, h),
            Viewport {
                x,
                y,
                w: w - 2 * x,
                h: h - 2 * y
            }
        )
    }
}

#[test]
fn borders_partition_client() {
    for (w, h) in [
        (1920, 1080),
        (960, 720),
        (801, 600),
        (800, 601),
        (799, 600),
        (1024, 1024),
        (1, 1),
    ] {
        let v = Viewport::fit(w, h);
        let mut regions = vec![Rect::new(v.x, v.y, v.w, v.h)];
        let mut area = v.w * v.h;
        for r in v.bars((w as _, h as _)) {
            assert!(0 <= r.l && r.l <= r.r && r.r <= w && 0 <= r.t && r.t <= r.b && r.b <= h);
            assert!(regions.iter().all(|s| s.intersect(r).empty()));
            area += (r.r - r.l) * (r.b - r.t);
            regions.push(r);
        }
        assert_eq!(area, w * h);
    }
}

#[test]
fn gdi_preserves_previous_frame_during_clear() {
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        assert!(!dc.is_null());
        let bitmap = CreateCompatibleBitmap(dc, 20, 20);
        assert!(!bitmap.is_null());
        let old = SelectObject(dc, bitmap);
        for (w, h) in [(17, 12), (16, 13), (20, 12), (12, 20), (16, 12)] {
            assert_ne!(PatBlt(dc, 0, 0, w, h, WHITENESS), 0);
            let v = Viewport::fit(w, h);
            v.clear_bars(dc, (w as _, h as _));
            for y in 0..h {
                for x in 0..w {
                    let inside = (v.x..v.x + v.w).contains(&x) && (v.y..v.y + v.h).contains(&y);
                    assert_eq!(GetPixel(dc, x, y), if inside { 0xffffff } else { 0 });
                }
            }
        }
        SelectObject(dc, old);
        DeleteObject(bitmap);
        DeleteDC(dc);
    }
}

pub enum Backend {
    Pending,
    D3d(Renderer),
    Gdi,
}
impl Backend {
    pub fn new() -> Self {
        Self::select(std::env::var("MODERN_AOI_BACKEND").ok().as_deref())
    }
    fn select(setting: Option<&str>) -> Self {
        match setting {
            Some("gdi") => Self::Gdi,
            Some("d3d11") => Self::Pending,
            // Avoid the driver address layout that exposes DAISOUNAN's camp bug.
            #[cfg(adm40)]
            _ => Self::Gdi,
            #[cfg(not(adm40))]
            _ => Self::Pending,
        }
    }
    fn submit(&mut self, draw: impl FnOnce(&mut Self) -> windows::core::Result<()>) -> bool {
        if !matches!(self, Self::Gdi) {
            match draw(self) {
                Ok(()) => {
                    diag::presented(true);
                    return true;
                }
                Err(e) => {
                    crate::trace(format_args!("D3D11 failed: {e}"));
                    diag::count("present_fallback");
                    *self = Self::Gdi;
                }
            }
        }
        diag::presented(false);
        false
    }
}
#[test]
fn profile_backend_and_overrides() {
    for setting in [None, Some(""), Some("invalid")] {
        assert_eq!(
            matches!(Backend::select(setting), Backend::Gdi),
            cfg!(adm40)
        );
    }
    assert!(matches!(Backend::select(Some("gdi")), Backend::Gdi));
    assert!(matches!(Backend::select(Some("d3d11")), Backend::Pending));
}
#[test]
fn sticky_fallback() {
    let mut backend = Backend::Pending;
    assert!(
        !backend.submit(|_| Err(windows::Win32::Graphics::Dxgi::DXGI_ERROR_DEVICE_REMOVED.into()))
    );
    assert!(!backend.submit(|_| panic!("retry")));
}
impl Canvas {
    pub fn dump_pair(
        &self,
        dir: &std::path::Path,
        r: Rect,
    ) -> Result<(), Box<dyn std::error::Error>> {
        std::fs::create_dir_all(dir)?;
        for (scale, frame) in [(1, &self.native), (2, &self.hd)] {
            let mut crop = Vec::new();
            for y in r.t as usize * scale..r.b as usize * scale {
                let start = y * self.width * scale;
                crop.extend_from_slice(
                    &frame[start + r.l as usize * scale..start + r.r as usize * scale],
                );
            }
            hd::save_frame(
                &dir.join(format!("frame-{scale}x.png")),
                (r.r - r.l) as usize * scale,
                &crop,
            )?;
        }
        Ok(())
    }

    pub unsafe fn present(&mut self, s: Screen, dc: usize, dirty: Option<Rect>) {
        let view = s.view().intersect(s.bounds());
        let area = dirty.unwrap_or(view).intersect(view);
        if area.empty() || s.zx <= 0 || s.zy <= 0 {
            return;
        }
        self.last_view = view;
        self.frame += 1;
        // AGS sets the versioned ANSI caption after Start.
        if matches!(self.frame, 10 | 60) {
            unsafe { crate::text::fix_title(s.hwnd as _) }
        }
        let capture = self.dump.is_some() && self.frame == self.capture;
        let sample =
            self.dump.is_some() && (capture || self.frame == 1 || self.frame.is_multiple_of(10));
        let started = std::time::Instant::now();
        unsafe { self.sync(s, if capture { view } else { area }, false) }
        if dc == 0 && s.hwnd == 0 {
            return;
        }
        unsafe {
            let memory = dc != 0 && GetObjectType(dc as _) == OBJ_MEMDC as u32;
            let Some((vp, size)) = (if memory {
                Some((
                    Viewport::fit(2 * s.vw, 2 * s.vh),
                    ((2 * s.vw) as _, (2 * s.vh) as _),
                ))
            } else {
                Viewport::client(s.hwnd as _)
            }) else {
                return;
            };
            let pitch = self.width * 2;
            let src = ((view.r - view.l) as u32 * 2, (view.b - view.t) as u32 * 2);
            let rows = &self.hd[2 * view.t as usize * pitch..];
            let left = 2 * view.l as usize;
            let mut dest = vp;
            dest.x += (s.dx + (view.l - s.sx) * s.zx / 100) * vp.w / s.vw;
            dest.y += (s.dy + (view.t - s.sy) * s.zy / 100) * vp.h / s.vh;
            dest.w = (view.r - view.l) * s.zx * vp.w / (100 * s.vw);
            dest.h = (view.b - view.t) * s.zy * vp.h / (100 * s.vh);
            let gpu = !memory
                && self.backend.submit(|backend| {
                    if matches!(backend, Backend::Pending) {
                        *backend = Backend::D3d(Renderer::new(s.hwnd, size)?);
                    }
                    let Backend::D3d(renderer) = backend else {
                        unreachable!()
                    };
                    renderer.draw(size, dest, src, &rows[left..], pitch)
                });
            if !gpu {
                let hdc = if dc == 0 {
                    GetDC(s.hwnd as _)
                } else {
                    dc as HDC
                };
                if hdc.is_null() {
                    return;
                }
                let info = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: size_of::<BITMAPINFOHEADER>() as _,
                        biWidth: pitch as _,
                        biHeight: -(src.1 as i32),
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let saved = SaveDC(hdc);
                if !memory {
                    vp.clear_bars(hdc, size);
                    IntersectClipRect(hdc, vp.x, vp.y, vp.x + vp.w, vp.y + vp.h);
                    SetStretchBltMode(hdc, HALFTONE);
                    SetBrushOrgEx(hdc, 0, 0, null_mut());
                }
                StretchDIBits(
                    hdc,
                    dest.x,
                    dest.y,
                    dest.w,
                    dest.h,
                    left as _,
                    0,
                    src.0 as _,
                    src.1 as _,
                    rows.as_ptr().cast(),
                    &info,
                    DIB_RGB_COLORS,
                    SRCCOPY,
                );
                RestoreDC(hdc, saved);
                if dc == 0 {
                    ReleaseDC(s.hwnd as _, hdc);
                }
            }
            if sample {
                let us = started.elapsed().as_micros();
                let mut client = RECT::default();
                GetClientRect(s.hwnd as _, &mut client);
                let dpi = windows_sys::Win32::UI::HiDpi::GetDpiForWindow(s.hwnd as _);
                let cache = &self.textures;
                crate::trace(format_args!(
                    "present={} sync_blit_us={us} client={}x{} dpi={dpi} hits={} loads={} bytes={} evictions={} iconic={} view={},{}",
                    self.frame,
                    client.right,
                    client.bottom,
                    cache.hits,
                    cache.loads,
                    cache.bytes,
                    cache.evictions,
                    IsIconic(s.hwnd as _),
                    view.l,
                    view.t
                ));
            }
        }
        if capture
            && let Some(dir) = &self.dump
            && let Err(e) = self.dump_pair(dir, view)
        {
            crate::trace(format_args!("frame capture: {e}"))
        }
    }
}
