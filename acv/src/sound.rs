//! Proxy only the DirectSound interfaces returned to the headless AGS engine.
//! Clamp secondary buffers, never the primary buffer or the Windows mixer.
use super::*;
use windows::Win32::Media::Audio::DirectSound::*;
use windows_sys::Win32::Foundation::{GetLastError, SetLastError};

type Create = unsafe extern "system" fn(*const GUID, *mut Object, *mut c_void) -> i32;
static CREATE: OnceLock<Create> = OnceLock::new();
static DEVICE: OnceLock<Slots> = OnceLock::new();
static BUFFER: OnceLock<Slots> = OnceLock::new();

pub(super) fn is_sound(table: *const usize) -> bool {
    [&DEVICE, &BUFFER]
        .iter()
        .any(|cell| cell.get().is_some_and(|v| v.as_ptr() == table))
}

pub(crate) unsafe fn install(slot: *mut usize) -> bool {
    unsafe {
        let kernel = GetModuleHandleA(c"kernel32.dll".as_ptr().cast());
        GetProcAddress(kernel, c"GetProcAddress".as_ptr().cast())
            .is_some_and(|p| *slot == p as usize && replace(slot, resolve as *const () as usize))
    }
}

unsafe extern "system" fn resolve(module: *mut c_void, name: *const u8) -> usize {
    unsafe {
        let Some(address) = GetProcAddress(module, name) else {
            return 0;
        };
        if (name as usize) <= u16::MAX as usize
            || std::ffi::CStr::from_ptr(name.cast()) != c"DirectSoundCreate"
        {
            return address as usize;
        }
        let error = GetLastError();
        let factory = CREATE.get_or_init(|| {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, Create>(address)
        });
        log(format_args!("headless_audio\tDirectSoundCreate\tresolved"));
        SetLastError(error);
        if *factory as usize == address as usize {
            create as *const () as usize
        } else {
            0
        }
    }
}

unsafe extern "system" fn create(id: *const GUID, out: *mut Object, outer: *mut c_void) -> i32 {
    unsafe {
        let hr = CREATE.get().unwrap()(id, out, outer);
        if hr >= 0 && !out.is_null() && !(*out).is_null() {
            let table = DEVICE.get_or_init(|| {
                let mut t = forwarding_table();
                t[index!(IDirectSound_Vtbl, CreateSoundBuffer)] =
                    create_buffer as *const () as usize;
                t[index!(IDirectSound_Vtbl, DuplicateSoundBuffer)] =
                    duplicate as *const () as usize;
                t
            });
            *out = wrap(*out, std::ptr::null_mut(), table, None);
        }
        hr
    }
}

unsafe fn wrap_buffer(device: Object, hr: i32, out: *mut Object) -> i32 {
    unsafe {
        if hr >= 0 && !out.is_null() && !(*out).is_null() {
            let table = BUFFER.get_or_init(|| {
                let mut t = forwarding_table();
                t[index!(IDirectSoundBuffer_Vtbl, Play)] = play as *const () as usize;
                t[index!(IDirectSoundBuffer_Vtbl, SetVolume)] = volume as *const () as usize;
                t
            });
            *out = wrap(*out, device, table, None);
        }
        hr
    }
}

unsafe extern "system" fn create_buffer(
    obj: Object,
    desc: *const DSBUFFERDESC,
    out: *mut Object,
    outer: *mut c_void,
) -> i32 {
    unsafe {
        let call = |d| invoke!(obj, IDirectSound, CreateSoundBuffer, d, out.cast(), outer);
        if desc.is_null() || (*desc).dwFlags & DSBCAPS_PRIMARYBUFFER != 0 {
            return call(desc);
        }
        // Older engines can pass the shorter DSBUFFERDESC1 prefix.
        let mut local = DSBUFFERDESC::default();
        let size = (*desc).dwSize as usize;
        if size == size_of::<DSBUFFERDESC>() || size == size_of::<DSBUFFERDESC1>() {
            std::ptr::copy_nonoverlapping(
                desc.cast::<u8>(),
                std::ptr::from_mut(&mut local).cast(),
                size,
            );
            local.dwFlags |= DSBCAPS_CTRLVOLUME;
            wrap_buffer(obj, call(&local), out)
        } else {
            wrap_buffer(obj, call(desc), out)
        }
    }
}
unsafe extern "system" fn duplicate(obj: Object, src: Object, out: *mut Object) -> i32 {
    unsafe {
        let raw = if !src.is_null() && BUFFER.get().is_some_and(|t| t.as_ptr() == *src) {
            inner(src)
        } else {
            src
        };
        let hr = invoke!(
            obj,
            IDirectSound,
            DuplicateSoundBuffer,
            raw.cast(),
            out.cast()
        );
        wrap_buffer(obj, hr, out)
    }
}
unsafe extern "system" fn volume(obj: Object, _requested: i32) -> i32 {
    unsafe { invoke!(obj, IDirectSoundBuffer, SetVolume, DSBVOLUME_MIN) }
}
unsafe extern "system" fn play(obj: Object, reserved: u32, priority: u32, flags: u32) -> i32 {
    unsafe {
        let mut level = 0;
        let verified = volume(obj, DSBVOLUME_MIN) >= 0
            && invoke!(obj, IDirectSoundBuffer, GetVolume, &mut level) >= 0
            && level == DSBVOLUME_MIN;
        let hr = if verified {
            invoke!(obj, IDirectSoundBuffer, Play, reserved, priority, flags)
        } else {
            windows::Win32::Foundation::E_FAIL.0
        };
        if let Some(log) = LOG.get() {
            log.once_with(
                format!(
                    "headless_audio\tDirectSound.Play\tvolume={level}\tverified={verified}\thr={hr}"
                ),
                std::convert::identity,
            );
        }
        hr
    }
}

#[test]
fn secondary_play_requires_silence_and_clamps_later_volume_changes() {
    static LEVEL: AtomicU32 = AtomicU32::new(0);
    static FAIL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    static PLAYS: AtomicU32 = AtomicU32::new(0);
    unsafe extern "system" fn set(_: Object, v: i32) -> i32 {
        LEVEL.store(v as u32, Ordering::Relaxed);
        0
    }
    unsafe extern "system" fn get(_: Object, p: *mut i32) -> i32 {
        unsafe {
            *p = LEVEL.load(Ordering::Relaxed) as i32;
        }
        if FAIL.load(Ordering::Relaxed) { -1 } else { 0 }
    }
    unsafe extern "system" fn start(_: Object, _: u32, _: u32, _: u32) -> i32 {
        PLAYS.fetch_add(1, Ordering::Relaxed);
        0
    }
    unsafe extern "system" fn free(_: Object) -> u32 {
        0
    }
    unsafe {
        let mut vt = fake_table();
        vt[index!(IUnknown_Vtbl, Release)] = free as *const () as usize;
        vt[index!(IDirectSoundBuffer_Vtbl, SetVolume)] = set as *const () as usize;
        vt[index!(IDirectSoundBuffer_Vtbl, GetVolume)] = get as *const () as usize;
        vt[index!(IDirectSoundBuffer_Vtbl, Play)] = start as *const () as usize;
        let mut raw = vt.as_ptr();
        let mut obj = std::ptr::from_mut(&mut raw);
        assert_eq!(wrap_buffer(std::ptr::null_mut(), 0, &mut obj), 0);
        let buffer = IDirectSoundBuffer::from_raw(obj.cast());
        buffer.Play(0, 0, 0).unwrap();
        buffer.SetVolume(0).unwrap();
        assert_eq!(buffer.GetVolume().unwrap(), DSBVOLUME_MIN);
        FAIL.store(true, Ordering::Relaxed);
        assert!(buffer.Play(0, 0, 0).is_err());
        assert_eq!(PLAYS.load(Ordering::Relaxed), 1);
    }
}
