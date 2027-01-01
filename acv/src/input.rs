//! Virtual buffered and immediate-mode input for the system mouse and keyboard.
use super::*;
use std::collections::VecDeque;
use windows::Win32::Devices::HumanInterfaceDevice::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MAPVK_VK_TO_VSC_EX, MapVirtualKeyW,
};

type Create = unsafe extern "system" fn(u32, u32, *const GUID, *mut Object, u32) -> i32;
static CREATE: OnceLock<Create> = OnceLock::new();
static FACTORY_TABLE: OnceLock<Slots> = OnceLock::new();
static MOUSE_TABLE: OnceLock<Slots> = OnceLock::new();
static KEYBOARD_TABLE: OnceLock<Slots> = OnceLock::new();
static FALLBACK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn enable_fallback() {
    FALLBACK.store(true, Ordering::Release);
}

pub(crate) fn fallback_active() -> bool {
    FALLBACK.load(Ordering::Acquire)
}

pub(crate) unsafe fn install(slot: *mut usize) {
    unsafe {
        if let Some(f) = GetProcAddress(
            GetModuleHandleA(c"dinput8.dll".as_ptr().cast()),
            c"DirectInput8Create".as_ptr().cast(),
        ) && *slot == f as usize
        {
            CREATE.get_or_init(|| std::mem::transmute::<usize, Create>(*slot));
            hooks::patch(slot, create_input as *const () as usize);
        }
    }
}

pub(super) fn is_input(table: *const usize) -> bool {
    [&FACTORY_TABLE, &KEYBOARD_TABLE, &MOUSE_TABLE]
        .iter()
        .any(|v| v.get().is_some_and(|t| t.as_ptr() == table))
}

unsafe extern "system" fn create_input(
    module: u32,
    version: u32,
    iid: *const GUID,
    out: *mut Object,
    outer: u32,
) -> i32 {
    unsafe {
        let hr = CREATE.get().unwrap()(module, version, iid, out, outer);
        if hr >= 0
            && outer == 0
            && [IDirectInput8W::IID, IDirectInput8A::IID].contains(&iid.read_unaligned())
        {
            let table = FACTORY_TABLE.get_or_init(|| {
                let mut t = forwarding_table();
                t[index!(IDirectInput8W_Vtbl, CreateDevice)] = create_device as *const () as usize;
                t
            });
            *out = wrap(*out, std::ptr::null_mut(), table, None);
        }
        hr
    }
}

unsafe extern "system" fn create_device(
    obj: Object,
    id: *const GUID,
    out: *mut Object,
    outer: *mut c_void,
) -> i32 {
    unsafe {
        // The ANSI and wide variants have identical signatures for these slots.
        let hr = invoke!(obj, IDirectInput8W, CreateDevice, id, out.cast(), outer);
        if hr >= 0
            && outer.is_null()
            && [GUID_SysMouse, GUID_SysKeyboard].contains(&id.read_unaligned())
        {
            let table = if id.read_unaligned() == GUID_SysMouse {
                &MOUSE_TABLE
            } else {
                &KEYBOARD_TABLE
            };
            let table = table.get_or_init(|| {
                let mut t = forwarding_table();
                t[index!(IDirectInputDevice8W_Vtbl, Acquire)] = acquire as *const () as usize;
                t[index!(IDirectInputDevice8W_Vtbl, GetDeviceData)] = events as *const () as usize;
                t[index!(IDirectInputDevice8W_Vtbl, GetDeviceState)] =
                    get_state as *const () as usize;
                t
            });
            *out = wrap(*out, obj, table, None);
        }
        hr
    }
}

unsafe extern "system" fn get_state(obj: Object, size: u32, out: *mut c_void) -> i32 {
    unsafe {
        if out.is_null() || !matches!(size, 16 | 20 | 256) {
            return invoke!(obj, IDirectInputDevice8W, GetDeviceState, size, out);
        }
        let data = std::slice::from_raw_parts_mut(out.cast::<u8>(), size as usize);
        data.fill(0);
        let pressed = |vk: i32| {
            let state = if crate::harness::active() {
                crate::harness::key_state(vk, false)
            } else {
                GetAsyncKeyState(vk)
            };
            (state as u16 >> 8) as u8
        };
        if size == 256 {
            for vk in 8..256 {
                if pressed(vk) != 0
                    && let Some(scan) = scan_code(vk as u32)
                {
                    data[scan as usize] = 128;
                }
            }
        } else {
            data[12] = pressed(1);
            data[13] = pressed(2);
            data[14] = pressed(4);
        }
        0
    }
}

unsafe extern "system" fn acquire(_: Object) -> i32 {
    0
}

fn scan_code(vk: u32) -> Option<u32> {
    let scan = unsafe { MapVirtualKeyW(vk, MAPVK_VK_TO_VSC_EX) };
    (scan != 0).then_some((scan & 127) | if scan > 255 { 128 } else { 0 })
}

static EVENTS: [Mutex<VecDeque<DIDEVICEOBJECTDATA>>; 2] =
    [const { Mutex::new(VecDeque::new()) }; 2];

fn push_event(mouse: bool, offset: u32, data: u32) {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    let mut q = EVENTS[mouse as usize].lock().unwrap();
    if q.len() == 256 {
        q.pop_front();
    }
    q.push_back(DIDEVICEOBJECTDATA {
        dwOfs: offset,
        dwData: data,
        dwTimeStamp: diagnostics::elapsed() as u32,
        dwSequence: NEXT.fetch_add(1, Ordering::Relaxed),
        uAppData: usize::MAX,
    });
}

pub(crate) fn enqueue(vk: usize, down: bool) {
    let mouse = matches!(vk, 1 | 2 | 4);
    let offset = match vk {
        1 => 12,
        2 => 13,
        4 => 14,
        _ => match scan_code(vk as u32) {
            Some(scan) => scan,
            None => return,
        },
    };
    push_event(mouse, offset, if down { 128 } else { 0 });
}

pub(crate) fn enqueue_wheel(delta: i16) {
    if delta != 0 {
        push_event(true, 8, delta as i32 as u32);
    }
}

pub(crate) fn enqueue_scan(scan: u32, down: bool) {
    if (1..256).contains(&scan) {
        push_event(false, scan, if down { 128 } else { 0 });
    }
}

unsafe extern "system" fn events(
    obj: Object,
    size: u32,
    data: *mut DIDEVICEOBJECTDATA,
    count: *mut u32,
    flags: u32,
) -> i32 {
    if count.is_null() || size as usize != size_of::<DIDEVICEOBJECTDATA>() {
        return D3DERR_INVALIDCALL.0;
    }
    unsafe {
        let mouse = MOUSE_TABLE.get().is_some_and(|t| t.as_ptr() == *obj);
        let mut q = EVENTS[mouse as usize].lock().unwrap();
        let n = q.len().min(*count as usize);
        if !data.is_null() {
            std::ptr::copy_nonoverlapping(q.make_contiguous().as_ptr(), data, n);
        }
        if flags & DIGDD_PEEK == 0 {
            q.drain(..n);
        }
        *count = n as u32;
        0
    }
}

#[test]
fn buffered_input_peek_and_release() {
    let mut table = MOUSE_TABLE.get_or_init(forwarding_table).as_ptr();
    let mut data = [DIDEVICEOBJECTDATA::default(); 4];
    let size = size_of::<DIDEVICEOBJECTDATA>() as u32;
    enqueue(1, true);
    enqueue(1, false);
    enqueue(4, true);
    enqueue_wheel(120);
    let mut count = 1;
    unsafe {
        assert_eq!(
            events(&mut table, size, data.as_mut_ptr(), &mut count, DIGDD_PEEK),
            0
        );
        assert_eq!((count, data[0].dwOfs, data[0].dwData), (1, 12, 128));
        count = 4;
        assert_eq!(
            events(&mut table, size, data.as_mut_ptr(), &mut count, 0),
            0
        );
        assert_eq!(
            (
                count,
                data[0].dwData,
                data[1].dwData,
                data[2].dwOfs,
                data[3].dwOfs,
                data[3].dwData as i32
            ),
            (4, 128, 0, 14, 8, 120)
        );
        assert_eq!(
            events(&mut table, size, data.as_mut_ptr(), &mut count, 0),
            0
        );
        assert_eq!(count, 0);
    }
    let mut kb = KEYBOARD_TABLE.get_or_init(forwarding_table).as_ptr();
    enqueue_scan(0x1c, true);
    enqueue_scan(0x1c, false);
    count = 2;
    unsafe {
        assert_eq!(events(&mut kb, size, data.as_mut_ptr(), &mut count, 0), 0);
        assert_eq!(
            (count, data[0].dwOfs, data[0].dwData, data[1].dwData),
            (2, 0x1c, 128, 0)
        );
    }
}

#[test]
fn real_dinput8_mouse_wrapper_roundtrip() {
    unsafe {
        let lib = LoadLibraryA(c"dinput8.dll".as_ptr().cast());
        assert!(!lib.is_null(), "dinput8.dll must load");
        let proc = GetProcAddress(lib, c"DirectInput8Create".as_ptr().cast())
            .expect("DirectInput8Create export");
        CREATE.get_or_init(|| {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, Create>(proc)
        });
        let mut factory: Object = std::ptr::null_mut();
        let hinst = GetModuleHandleW(std::ptr::null()) as u32;
        let hr = create_input(hinst, 0x0800, &IDirectInput8W::IID, &mut factory, 0);
        assert!(
            hr >= 0 && !factory.is_null(),
            "create_input failed: 0x{hr:x}"
        );
        let mut mouse: Object = std::ptr::null_mut();
        let hr = create_device(factory, &GUID_SysMouse, &mut mouse, std::ptr::null_mut());
        assert!(
            hr >= 0 && !mouse.is_null(),
            "CreateDevice(SysMouse) failed: 0x{hr:x}"
        );
        assert!(is_input(*mouse), "SysMouse must be wrapped");
        assert_eq!(acquire(mouse), 0);
        enqueue(1, true);
        enqueue(1, false);
        let mut buf = [DIDEVICEOBJECTDATA::default(); 2];
        let mut count = 2u32;
        let hr = events(
            mouse,
            size_of::<DIDEVICEOBJECTDATA>() as u32,
            buf.as_mut_ptr(),
            &mut count,
            0,
        );
        assert_eq!(hr, 0);
        assert_eq!(
            (count, buf[0].dwOfs, buf[0].dwData, buf[1].dwData),
            (2, 12, 128, 0)
        );
        release(mouse);
        release(factory);
    }
}
