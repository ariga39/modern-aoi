//! Silence AGS DirectSound and SDW OpenAL without changing the system mixer.
use super::*;
use std::path::Path;

const AL_GAIN: i32 = 0x100a;
struct Audio {
    listener: unsafe extern "C" fn(i32, f32),
    get: unsafe extern "C" fn(i32, *mut f32),
    play: unsafe extern "C" fn(u32),
}
static AUDIO: OnceLock<Audio> = OnceLock::new();

impl Audio {
    unsafe fn play_muted(&self, source: u32) -> bool {
        let mut gain = f32::NAN;
        unsafe {
            (self.listener)(AL_GAIN, 0.0);
            (self.get)(AL_GAIN, &mut gain);
            if gain != 0.0 {
                return false;
            }
            (self.play)(source);
        }
        true
    }
}

unsafe extern "C" fn play(source: u32) {
    if let Some(audio) = AUDIO.get() {
        let muted = unsafe { audio.play_muted(source) };
        if let Some(log) = LOG.get() {
            log.once_with(
                format!("headless_audio\tOpenAL\tzero_gain_verified={muted}"),
                std::convert::identity,
            );
        }
    }
}

pub(crate) unsafe fn mute(game: &Path) -> bool {
    // AGS resolves its DirectSound factory at runtime, outside SDW.
    for name in [c"Ags4.dll", c"Ags5.dll"] {
        let module = unsafe { GetModuleHandleA(name.as_ptr().cast()) };
        if module.is_null() {
            continue;
        }
        if let Some(slot) =
            Imports::loaded(module).and_then(|data| data.slot(b"kernel32.dll", b"GetProcAddress"))
            && !unsafe { com::sound::install(slot) }
        {
            return false;
        }
    }
    let path = game.join("SDW7.dll");
    if !path.exists() {
        log(format_args!("headless_audio\tSDW7_absent"));
        return true;
    }
    // AGS loads SDW on demand. Keep a reference so its import stays redirected
    // across engine sound resets and through the final window teardown.
    let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    unsafe {
        let sdw = LoadLibraryW(path.as_ptr());
        if sdw.is_null() {
            return false;
        }
        let Some(slot) =
            Imports::loaded(sdw).and_then(|data| data.slot(b"OpenAL32.dll", b"alSourcePlay"))
        else {
            return false;
        };
        let module = GetModuleHandleA(c"OpenAL32.dll".as_ptr().cast());
        if module.is_null() {
            return false;
        }
        let (Some(native), Some(listener), Some(get)) = (
            GetProcAddress(module, c"alSourcePlay".as_ptr().cast()),
            GetProcAddress(module, c"alListenerf".as_ptr().cast()),
            GetProcAddress(module, c"alGetListenerf".as_ptr().cast()),
        ) else {
            return false;
        };
        if *slot != native as usize
            || AUDIO
                .set(Audio {
                    listener: std::mem::transmute::<
                        unsafe extern "system" fn() -> isize,
                        unsafe extern "C" fn(i32, f32),
                    >(listener),
                    get: std::mem::transmute::<
                        unsafe extern "system" fn() -> isize,
                        unsafe extern "C" fn(i32, *mut f32),
                    >(get),
                    play: std::mem::transmute::<
                        unsafe extern "system" fn() -> isize,
                        unsafe extern "C" fn(u32),
                    >(native),
                })
                .is_err()
        {
            return false;
        }
        replace(slot, play as *const () as usize)
    }
}

#[cfg(test)]
#[test]
fn play_only_after_zero_gain_readback() {
    static PLAYED: AtomicU32 = AtomicU32::new(0);
    static GAIN: AtomicU32 = AtomicU32::new(1f32.to_bits());
    unsafe extern "C" fn set(param: i32, value: f32) {
        if param == AL_GAIN {
            GAIN.store(value.to_bits(), Ordering::Relaxed);
        }
    }
    unsafe extern "C" fn get(_: i32, out: *mut f32) {
        unsafe {
            *out = f32::from_bits(GAIN.load(Ordering::Relaxed));
        }
    }
    unsafe extern "C" fn unavailable(_: i32, _: *mut f32) {}
    unsafe extern "C" fn native(id: u32) {
        PLAYED.store(id, Ordering::Relaxed);
    }
    let mut audio = Audio {
        listener: set,
        get,
        play: native,
    };
    assert!(unsafe { audio.play_muted(17) });
    audio.get = unavailable;
    assert!(!unsafe { audio.play_muted(18) });
    assert_eq!(PLAYED.load(Ordering::Relaxed), 17);
}
