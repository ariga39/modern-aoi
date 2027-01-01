//! PGSV captures the desktop via BitBlt. Keep a GPU copy before DISCARD
//! presentation, and only perform CPU readback when viewport zero is requested.
use super::*;
use std::{ptr::null_mut, sync::atomic::AtomicBool};
use windows_sys::Win32::Graphics::Gdi::*;

pub(crate) static ENABLED: AtomicBool = AtomicBool::new(false);
static LAST: Mutex<Option<Presented>> = Mutex::new(None);

struct Presented {
    owner: Object,
    thread: u32,
    scene: Scene,
    format: D3DFORMAT,
    full: Option<IDirect3DSurface9>,
}

// LAST serializes all access and invalidation. Only the presenting
// thread uses the surface. Reset/Release remove it before device teardown.
unsafe impl Send for Presented {}

impl Presented {
    fn device(&self) -> &IDirect3DDevice9 {
        unsafe { native(self.owner) }
    }
    fn target(&self, [w, h]: [u32; 2]) -> Option<IDirect3DSurface9> {
        let mut out = None;
        unsafe {
            self.device()
                .CreateRenderTarget(
                    w,
                    h,
                    self.format,
                    D3DMULTISAMPLE_NONE,
                    0,
                    false,
                    &mut out,
                    null_mut(),
                )
                .ok()?;
        }
        out
    }
    fn stretch(
        &self,
        src: &IDirect3DSurface9,
        dst: &IDirect3DSurface9,
        filter: D3DTEXTUREFILTERTYPE,
    ) -> bool {
        unsafe {
            self.device()
                .StretchRect(src, std::ptr::null(), dst, std::ptr::null(), filter)
                .is_ok()
        }
    }
    fn stage(&mut self) -> Option<()> {
        unsafe {
            let back = self
                .device()
                .GetBackBuffer(0, 0, D3DBACKBUFFER_TYPE_MONO)
                .ok()?;
            if self.full.is_none() {
                let mut desc = D3DSURFACE_DESC::default();
                back.GetDesc(&mut desc).ok()?;
                let size = self.scene.size.map(|v| v * 2);
                if !matches!(desc.Format, D3DFMT_A8R8G8B8 | D3DFMT_X8R8G8B8)
                    || [desc.Width, desc.Height] != size
                {
                    return None;
                }
                self.format = desc.Format;
                self.full = self.target(size);
            }
            self.stretch(&back, self.full.as_ref()?, D3DTEXF_NONE)
                .then_some(())
        }
    }
    fn download(
        device: &IDirect3DDevice9,
        format: D3DFORMAT,
        src: &IDirect3DSurface9,
        [w, h]: [u32; 2],
    ) -> Option<Vec<u8>> {
        unsafe {
            let mut out = None;
            device
                .CreateOffscreenPlainSurface(w, h, format, D3DPOOL_SYSTEMMEM, &mut out, null_mut())
                .ok()?;
            let sys = out?;
            device.GetRenderTargetData(src, &sys).ok()?;
            let mut map = D3DLOCKED_RECT::default();
            sys.LockRect(&mut map, std::ptr::null(), D3DLOCK_READONLY as u32)
                .ok()?;
            let pitch = map.Pitch as u32;
            let bits = map.pBits.cast::<u8>();
            let row = w * 4;
            let mut pixels = vec![0; (row * h) as usize];
            let ok = pitch >= row
                && !bits.is_null()
                && pitch
                    .checked_mul(h)
                    .and_then(|n| n.checked_add(bits as u32))
                    .is_some();
            if ok {
                for (y, line) in pixels.chunks_exact_mut(row as usize).enumerate() {
                    std::ptr::copy_nonoverlapping(
                        bits.add(y * pitch as usize),
                        line.as_mut_ptr(),
                        line.len(),
                    );
                }
            }
            if sys.UnlockRect().is_err() || !ok {
                return None;
            }
            for px in pixels.as_chunks_mut::<4>().0 {
                px[3] = 255
            }
            Some(pixels)
        }
    }
    fn pixels(&self) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
        let size = self.scene.size;
        let full = self.full.as_ref()?;
        let low = self.target(size).and_then(|dst| {
            self.stretch(full, &dst, D3DTEXF_LINEAR)
                .then(|| Self::download(self.device(), self.format, &dst, size))
                .flatten()
        });
        let high = Self::download(self.device(), self.format, full, size.map(|v| v * 2));
        let low = low.or_else(|| Some(reduce(high.as_ref()?, size)))?;
        Some((low, high))
    }
}

// A 2:1 box average is the CPU equivalent of a centered linear sample.
fn reduce(high: &[u8], [w, h]: [u32; 2]) -> Vec<u8> {
    let mut out = vec![0; (w * h * 4) as usize];
    let stride = w as usize * 8;
    for (y, row) in out.chunks_exact_mut(stride / 2).enumerate() {
        for (i, p) in row.iter_mut().enumerate() {
            let a = 2 * y * stride + i / 4 * 8 + i % 4;
            *p = ((high[a] as u16
                + high[a + 4] as u16
                + high[a + stride] as u16
                + high[a + stride + 4] as u16
                + 2)
                / 4) as u8;
        }
    }
    out
}

pub(super) fn stage(obj: Object, scene: Scene) {
    if !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    let mut last = LAST.lock().unwrap();
    if last
        .as_ref()
        .is_none_or(|p| p.owner != obj || p.scene.size != scene.size)
    {
        *last = Some(Presented {
            owner: obj,
            thread: unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() },
            scene,
            format: D3DFMT_UNKNOWN,
            full: None,
        });
    }
    let p = last.as_mut().unwrap();
    if scene.size.contains(&0)
        || u64::from(scene.size[0]) * u64::from(scene.size[1]) > 4096 * 2160
        || p.stage().is_none()
    {
        p.full = None;
    }
}
pub(super) fn clear(obj: Object) {
    if !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    let mut last = LAST.lock().unwrap();
    if last.as_ref().is_some_and(|p| p.owner == obj) {
        *last = None
    }
}

fn bitmap(scene: Scene, pixels: Option<&[u8]>) -> Option<u32> {
    unsafe {
        let [w, h] = scene.size;
        let mut info = BITMAPINFO::default();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = w as i32;
        info.bmiHeader.biHeight = -(h as i32);
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        let mut bits = null_mut();
        let bmp = CreateDIBSection(null_mut(), &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if bmp.is_null() {
            return None;
        }
        if let Some(data) = pixels {
            std::ptr::copy_nonoverlapping(data.as_ptr(), bits.cast(), data.len());
            return Some(bmp as u32);
        }
        // If GPU readback fails, copy the fitted client viewport, excluding bars.
        let hwnd = scene.hwnd as _;
        let src = GetDC(hwnd);
        let dst = CreateCompatibleDC(src);
        let old = SelectObject(dst, bmp);
        let mut c = RECT::default();
        GetClientRect(hwnd, &mut c);
        let r = window::fit(scene.size, c.right, c.bottom);
        SetStretchBltMode(dst, HALFTONE);
        let ok = !src.is_null()
            && !old.is_null()
            && c.right > 0
            && c.bottom > 0
            && StretchBlt(
                dst,
                0,
                0,
                w as i32,
                h as i32,
                src,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SRCCOPY,
            ) != 0;
        SelectObject(dst, old);
        DeleteDC(dst);
        ReleaseDC(hwnd, src);
        if !ok {
            DeleteObject(bmp);
            return None;
        }
        Some(bmp as u32)
    }
}

pub(crate) fn capture() -> Option<u32> {
    let last = LAST.lock().unwrap();
    let p = last.as_ref()?;
    if p.thread != unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() } {
        let scene = p.scene;
        drop(last);
        return bitmap(scene, None);
    }
    let Some((low, high)) = p.pixels() else {
        let scene = p.scene;
        drop(last);
        log(format_args!("transition_capture\tclient_fallback"));
        return bitmap(scene, None);
    };
    let bmp = bitmap(p.scene, Some(&low))?;
    if let Some(high) = high {
        unsafe { texture::remember(p.owner, p.scene.size, &low, high) }
    }
    log(format_args!(
        "transition_capture\t{}x{}\tcrc={:08x}",
        p.scene.size[0],
        p.scene.size[1],
        crc32fast::hash(&low)
    ));
    Some(bmp)
}

/// Read the live surface before DISCARD presentation, including at native scale.
pub(super) fn snapshot_bgra(obj: Object) -> Option<([u32; 2], Vec<u8>)> {
    unsafe {
        let device = native::<IDirect3DDevice9>(obj);
        let back = device.GetBackBuffer(0, 0, D3DBACKBUFFER_TYPE_MONO).ok()?;
        let mut desc = D3DSURFACE_DESC::default();
        back.GetDesc(&mut desc).ok()?;
        let size = [desc.Width, desc.Height];
        if !matches!(desc.Format, D3DFMT_A8R8G8B8 | D3DFMT_X8R8G8B8)
            || size.contains(&0)
            || u64::from(desc.Width) * u64::from(desc.Height) > 8192 * 4320
        {
            return None;
        }
        Some((size, Presented::download(device, desc.Format, &back, size)?))
    }
}
