//! Standard D3D9 interfaces. Never change runtime-owned vtables.
use super::*;
use windows::{
    Win32::{
        Foundation::{E_NOINTERFACE, E_POINTER, HWND},
        Graphics::Direct3D9::*,
    },
    core::{BOOL, GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface},
};
use windows_numerics::Matrix4x4;

// d3d9.h defines these as MAKE_D3DHRESULT macros, absent from Win32 metadata.
fn device_lost(hr: i32) -> bool {
    matches!(hr as u32, 0x88760868 | 0x88760869)
}
#[cfg(test)]
const D3DERR_DEVICELOST: HRESULT = HRESULT(0x88760868u32 as i32);
const D3DERR_INVALIDCALL: HRESULT = HRESULT(0x8876086cu32 as i32);

// The x86 forwarding array is checked against the SDK's longest vtable.
// Keep unobserved calls as tail jumps instead of implementing every method.
const SLOT_COUNT: usize = size_of::<IDirect3DDevice9_Vtbl>() / size_of::<usize>();
type Slots = [usize; SLOT_COUNT];
macro_rules! index {
    ($vt:ty, $method:ident) => {
        std::mem::offset_of!($vt, $method) / size_of::<usize>()
    };
}

use std::sync::atomic::{AtomicU32, Ordering};
use windows_sys::Win32::{Foundation::RECT, UI::WindowsAndMessaging::GetClientRect};

type Object = *mut *const usize;
type Factory = unsafe extern "system" fn(u32) -> Option<IDirect3D9>;
static FACTORY: OnceLock<Factory> = OnceLock::new();

pub(super) unsafe fn observe(base: *mut c_void, data: &[u8]) -> bool {
    unsafe {
        let Some(p) = slot(base, data, b"d3d9.dll", b"Direct3DCreate9") else {
            return false;
        };
        if FACTORY
            .set(std::mem::transmute::<usize, Factory>(*p))
            .is_err()
        {
            return false;
        }
        hooks::patch(p, create as *const () as usize)
    }
}

#[repr(C)]
struct Adapter {
    table: *const usize,
    inner: IUnknown,
    refs: AtomicU32,
    parent: Object,
    scene: Mutex<Option<Scene>>,
    transition: std::sync::atomic::AtomicBool,
    presentation: Mutex<[u32; 3]>,
    cache: Mutex<texture::Cache>,
    image: Option<Mutex<texture::Upload>>,
    vb: Option<Mutex<VbShadow>>,
}

struct VbShadow {
    size: usize,
    locked: Option<(usize, usize, *mut u8)>,
}
unsafe impl Send for VbShadow {}
static VB_TABLE: OnceLock<Slots> = OnceLock::new();

// For unobserved methods replace only the stdcall this argument and tail-call
// the corresponding slot. The native callee owns the rest of the stack.
#[unsafe(naked)]
unsafe extern "system" fn pass<const I: usize>() {
    std::arch::naked_asm!(
        "mov eax, [esp+4]",
        "mov eax, [eax+{inner}]",
        "mov [esp+4], eax",
        "mov eax, [eax]",
        "jmp [eax+{method}]",
        inner = const std::mem::offset_of!(Adapter, inner),
        method = const I * size_of::<usize>(),
    );
}
// The adapter owns the original interface pointer, without querying for
// another identity. Only borrow the interface corresponding to its proxy.
unsafe fn native<'a, T: Interface>(obj: Object) -> &'a T {
    unsafe { &*std::ptr::addr_of!((*obj.cast::<Adapter>()).inner).cast::<T>() }
}
unsafe fn inner(obj: Object) -> Object {
    unsafe { native::<IUnknown>(obj).as_raw().cast() }
}

// Calling the generated vtable preserves positive HRESULTs and raw out
// parameters that the convenience Result<()> projection would discard.
macro_rules! invoke {
    ($obj:expr, $ty:ty, $method:ident $(, $arg:expr)* $(,)?) => {{
        let interface = native::<$ty>($obj);
        (interface.vtable().$method)(interface.as_raw() $(, $arg)*).0
    }};
}

fn forwarding_table() -> Slots {
    let mut slots = include!(concat!(env!("OUT_DIR"), "/slots.rs"));
    slots[index!(IUnknown_Vtbl, QueryInterface)] = query as *const () as usize;
    slots[index!(IUnknown_Vtbl, AddRef)] = add as *const () as usize;
    slots[index!(IUnknown_Vtbl, Release)] = release as *const () as usize;
    slots
}

#[path = "readback.rs"]
pub(crate) mod readback;
#[path = "scene.rs"]
mod scene;
use scene::*;
#[path = "input.rs"]
pub(crate) mod input;
#[path = "sound.rs"]
pub(crate) mod sound;
#[path = "texture.rs"]
pub(crate) mod texture;
unsafe extern "system" fn query(obj: Object, id: *const GUID, out: *mut Object) -> i32 {
    unsafe {
        if out.is_null() || id.is_null() {
            return E_POINTER.0;
        }
        let iid = id.read_unaligned();
        if (*obj.cast::<Adapter>()).image.is_some()
            || input::is_input(*obj)
            || sound::is_sound(*obj)
        {
            return texture::query_image(obj, iid, out);
        }
        let supported = if (*obj.cast::<Adapter>()).vb.is_some() {
            iid == IDirect3DResource9::IID || iid == IDirect3DVertexBuffer9::IID
        } else if (*obj.cast::<Adapter>()).parent.is_null() {
            iid == IDirect3D9::IID
        } else {
            iid == IDirect3DDevice9::IID
        };
        if supported || iid == IUnknown::IID {
            add(obj);
            *out = obj;
            0
        } else {
            *out = std::ptr::null_mut();
            E_NOINTERFACE.0
        }
    }
}
unsafe extern "system" fn add(obj: Object) -> u32 {
    unsafe {
        (*obj.cast::<Adapter>())
            .refs
            .fetch_add(1, Ordering::Relaxed)
            + 1
    }
}
unsafe extern "system" fn release(obj: Object) -> u32 {
    unsafe {
        let ptr = obj.cast::<Adapter>();
        let left = (*ptr).refs.fetch_sub(1, Ordering::AcqRel) - 1;
        if left == 0 {
            readback::clear(obj);
            let adapter = Box::from_raw(ptr);
            if adapter.vb.is_some() {
                crate::harness::vb_remove(ptr as u32);
            }
            drop(adapter.cache);
            drop(adapter.inner);
            if !adapter.parent.is_null() {
                release(adapter.parent);
            }
        }
        left
    }
}
unsafe extern "system" fn get_parent(obj: Object, out: *mut Object) -> i32 {
    unsafe {
        if out.is_null() {
            return D3DERR_INVALIDCALL.0;
        }
        let parent = (*obj.cast::<Adapter>()).parent;
        add(parent);
        *out = parent;
        0
    }
}
unsafe fn factory_proxy(obj: Object) -> Object {
    static FACT: OnceLock<Slots> = OnceLock::new();
    let table = FACT.get_or_init(|| {
        let mut t = forwarding_table();
        t[index!(IDirect3D9_Vtbl, CreateDevice)] = device as *const () as usize;
        t
    });
    unsafe { wrap(obj, std::ptr::null_mut(), table, None) }
}

unsafe fn wrap(
    native: Object,
    parent: Object,
    table: &'static Slots,
    image: Option<texture::Upload>,
) -> Object {
    unsafe { wrap_full(native, parent, table, image, None) }
}
unsafe fn wrap_full(
    native: Object,
    parent: Object,
    table: &'static Slots,
    image: Option<texture::Upload>,
    vb: Option<VbShadow>,
) -> Object {
    if !parent.is_null() {
        unsafe { add(parent) };
    }
    Box::into_raw(Box::new(Adapter {
        table: table.as_ptr(),
        inner: unsafe { IUnknown::from_raw(native.cast()) },
        refs: AtomicU32::new(1),
        parent,
        scene: Mutex::new(None),
        transition: Default::default(),
        presentation: Mutex::default(),
        cache: Mutex::new(Default::default()),
        image: image.map(Mutex::new),
        vb: vb.map(Mutex::new),
    }))
    .cast()
}

unsafe extern "system" fn vb_lock(
    obj: Object,
    offset: u32,
    size: u32,
    out: *mut *mut c_void,
    flags: u32,
) -> i32 {
    unsafe {
        let hr = invoke!(obj, IDirect3DVertexBuffer9, Lock, offset, size, out, flags);
        if hr >= 0 && (flags & D3DLOCK_READONLY as u32) == 0 && !out.is_null() && !(*out).is_null()
        {
            let mut vb = (*obj.cast::<Adapter>())
                .vb
                .as_ref()
                .unwrap()
                .lock()
                .unwrap();
            let len = if size == 0 {
                vb.size.saturating_sub(offset as usize)
            } else {
                size as usize
            };
            vb.locked = (len <= vb.size.saturating_sub(offset as usize)).then_some((
                offset as usize,
                len,
                (*out).cast(),
            ));
        }
        hr
    }
}

unsafe extern "system" fn vb_unlock(obj: Object) -> i32 {
    unsafe {
        let pending = (*obj.cast::<Adapter>())
            .vb
            .as_ref()
            .unwrap()
            .lock()
            .unwrap()
            .locked
            .take();
        if let Some((offset, len, ptr)) = pending
            && len > 0
            && len <= (16 << 20)
        {
            crate::harness::vb_write(obj as u32, offset, std::slice::from_raw_parts(ptr, len));
        }
        invoke!(obj, IDirect3DVertexBuffer9, Unlock)
    }
}

unsafe extern "system" fn create_vb(
    obj: Object,
    length: u32,
    usage: u32,
    fvf: u32,
    pool: u32,
    out: *mut Object,
    shared: u32,
) -> i32 {
    unsafe {
        let hr = invoke!(
            obj,
            IDirect3DDevice9,
            CreateVertexBuffer,
            length,
            usage,
            fvf,
            D3DPOOL(pool as _),
            out.cast(),
            shared as _
        );
        if hr >= 0 && crate::harness::enabled() && !out.is_null() && !(*out).is_null() {
            let table = VB_TABLE.get_or_init(|| {
                let mut t = forwarding_table();
                t[index!(IDirect3DResource9_Vtbl, GetDevice)] = get_parent as *const () as usize;
                t[index!(IDirect3DVertexBuffer9_Vtbl, Lock)] = vb_lock as *const () as usize;
                t[index!(IDirect3DVertexBuffer9_Vtbl, Unlock)] = vb_unlock as *const () as usize;
                t
            });
            *out = wrap_full(
                *out,
                obj,
                table,
                None,
                Some(VbShadow {
                    size: length as usize,
                    locked: None,
                }),
            );
        }
        hr
    }
}

unsafe extern "system" fn stream_source(
    obj: Object,
    stream: u32,
    vb: Object,
    offset: u32,
    stride: u32,
) -> i32 {
    unsafe {
        let wrapped = !vb.is_null() && VB_TABLE.get().is_some_and(|vt| vt.as_ptr() == *vb);
        let native_vb = if wrapped { inner(vb).cast() } else { vb.cast() };
        let hr = invoke!(
            obj,
            IDirect3DDevice9,
            SetStreamSource,
            stream,
            native_vb,
            offset,
            stride
        );
        if hr >= 0 {
            crate::harness::set_stream_source(
                stream,
                if wrapped { vb as u32 } else { 0 },
                offset,
                stride,
            );
        }
        hr
    }
}

unsafe extern "system" fn render_state(obj: Object, state_id: u32, value: u32) -> i32 {
    let hr = unsafe {
        invoke!(
            obj,
            IDirect3DDevice9,
            SetRenderState,
            D3DRENDERSTATETYPE(state_id as _),
            value
        )
    };
    if hr >= 0 && state_id == D3DRS_TEXTUREFACTOR.0 as u32 {
        crate::harness::set_texture_factor(value);
    }
    hr
}

unsafe extern "system" fn vertex_decl(obj: Object, decl: u32) -> i32 {
    unsafe {
        let hr = invoke!(obj, IDirect3DDevice9, SetVertexDeclaration, decl as _);
        if hr >= 0 && crate::harness::enabled() {
            // Declaration addresses may be reused after Release.
            let mut elems = [D3DVERTEXELEMENT9::default(); 65];
            let mut count = elems.len() as u32;
            let layout = if let Some(d) =
                IDirect3DVertexDeclaration9::from_raw_borrowed(&(decl as *mut c_void))
                && d.GetDeclaration(elems.as_mut_ptr(), &mut count).is_ok()
                && let Some(fields) = elems.get(..count as usize)
            {
                crate::harness::VertexLayout::from_elements(fields)
            } else {
                Default::default()
            };
            crate::harness::set_layout(layout);
        }
        hr
    }
}

unsafe extern "system" fn set_fvf(obj: Object, fvf: u32) -> i32 {
    let hr = unsafe { invoke!(obj, IDirect3DDevice9, SetFVF, fvf) };
    if hr >= 0 && crate::harness::enabled() {
        crate::harness::set_layout(crate::harness::VertexLayout::from_fvf(fvf));
    }
    hr
}
unsafe extern "system" fn create(sdk: u32) -> Object {
    unsafe {
        let obj: Object = FACTORY.get().unwrap()(sdk)
            .map_or(std::ptr::null_mut(), |factory| factory.into_raw().cast());
        log(format_args!("Direct3DCreate9\t{sdk}\t{obj:p}"));
        if !obj.is_null() {
            return factory_proxy(obj);
        }
        obj
    }
}
unsafe fn params(event: &str, pp: *const D3DPRESENT_PARAMETERS, focus: u32) {
    unsafe {
        if pp.is_null() {
            return;
        }
        let p =
            std::slice::from_raw_parts(pp.cast::<u32>(), size_of::<D3DPRESENT_PARAMETERS>() / 4);
        let hwnd = if (*pp).hDeviceWindow.0.is_null() {
            focus
        } else {
            (*pp).hDeviceWindow.0 as u32
        };
        let mut rect = RECT::default();
        GetClientRect(hwnd as _, &mut rect);
        log(format_args!(
            "{event}\t{}x{}\tfmt={}\twindowed={}\thwnd={hwnd:x}\tclient={}x{}\tparams={p:x?}",
            (*pp).BackBufferWidth,
            (*pp).BackBufferHeight,
            (*pp).BackBufferFormat.0,
            (*pp).Windowed.0,
            rect.right,
            rect.bottom
        ));
    }
}
unsafe extern "system" fn device(
    obj: Object,
    adapter: u32,
    kind: u32,
    focus: u32,
    flags: u32,
    pp: *mut D3DPRESENT_PARAMETERS,
    out: *mut Object,
) -> i32 {
    unsafe {
        params("CreateDevice.in", pp, focus);
        let mut scene = Scene::request(obj, adapter, kind, focus, pp);
        let hr = negotiate(&mut scene, pp, |p| {
            invoke!(
                obj,
                IDirect3D9,
                CreateDevice,
                adapter,
                D3DDEVTYPE(kind as _),
                HWND(focus as _),
                flags,
                p,
                out.cast()
            )
        });
        log(format_args!(
            "CreateDevice\t{hr:x}\tflags={flags:x}\tadapter={adapter}\tkind={kind}\tfocus={focus:x}"
        ));
        if hr >= 0 && !out.is_null() && !(*out).is_null() {
            params("CreateDevice.out", pp, focus);
            *out = attach(*out, obj);
            set_scene(*out, scene);
            record_output(*out, pp, focus, scene);
            if scene.is_none() && crate::harness::active() && !pp.is_null() {
                let h = if (*pp).hDeviceWindow.0.is_null() {
                    focus
                } else {
                    (*pp).hDeviceWindow.0 as u32
                };
                crate::harness::set_window(h, [(*pp).BackBufferWidth, (*pp).BackBufferHeight]);
                if h != 0 && (*pp).BackBufferWidth > 0 && (*pp).BackBufferHeight > 0 {
                    window::attach(h, [(*pp).BackBufferWidth, (*pp).BackBufferHeight]);
                }
            }
        }
        hr
    }
}

unsafe extern "system" fn cooperative(obj: Object) -> i32 {
    unsafe {
        let hr = diagnostics::hr(
            "TestCooperativeLevel",
            invoke!(obj, IDirect3DDevice9, TestCooperativeLevel),
        );
        if device_lost(hr) {
            crate::harness::lost();
        }
        if hr < 0 {
            readback::clear(obj)
        }
        hr
    }
}
unsafe extern "system" fn reset(obj: Object, pp: *mut D3DPRESENT_PARAMETERS) -> i32 {
    unsafe {
        readback::clear(obj);
        (*obj.cast::<Adapter>())
            .cache
            .lock()
            .unwrap()
            .clear_frames();
        params("Reset.in", pp, 0);
        let mut scene = state(obj).map(|s| s.updated(pp));
        let hr = negotiate(&mut scene, pp, |p| invoke!(obj, IDirect3DDevice9, Reset, p));
        if device_lost(hr) {
            crate::harness::lost()
        } else if hr == 0 {
            crate::harness::reset_ok()
        }
        log(format_args!("Reset\thr=0x{hr:08x}"));
        if hr >= 0 {
            (*obj.cast::<Adapter>())
                .transition
                .store(false, Ordering::Relaxed);
            set_scene(obj, scene);
            record_output(obj, pp, 0, scene);
            params("Reset.out", pp, 0)
        }
        hr
    }
}

// Each intercepted x86 argument occupies exactly one word. Convert those
// words at the ABI boundary, retaining the original values for diagnostics.
macro_rules! methods {
    ($($name:ident($($arg:ident $(: $kind:ident)?),+)),+) => {
        $(
            #[allow(non_snake_case)]
            unsafe extern "system" fn $name(obj: Object, $($arg: u32),+) -> i32 {
                unsafe {
                    if crate::harness::enabled() {
                        let args: &[u32] = &[$($arg),+];
                        match (stringify!($name), args) {
                            ("DrawIndexedPrimitive", [_, base, min, verts, ..]) => {
                                crate::harness::record_draw_indexed(*base as i32, *min, *verts);
                            }
                            ("DrawPrimitive", [kind, start, count, ..]) => {
                                crate::harness::record_draw_primitive(*start, *count, *kind);
                            }
                            ("DrawPrimitiveUP", [kind, count, data, stride, ..]) => {
                                let verts = match *kind {
                                    4 => count.saturating_mul(3),
                                    5 | 6 => count.saturating_add(2),
                                    _ => 0,
                                };
                                crate::harness::record_draw_up(*data as *const u8, *stride, 0, verts);
                            }
                            ("DrawIndexedPrimitiveUP", [_, min, verts, _, _, _, data, stride, ..]) => {
                                crate::harness::record_draw_up(
                                    *data as *const u8,
                                    *stride,
                                    *min, *verts,
                                );
                            }
                            _ => {}
                        }
                    }
                    let call = || invoke!(obj, IDirect3DDevice9, $name, $(methods!(@arg $arg $($kind)?)),+);
                    let hr = if stringify!($name).starts_with("Draw") && crate::harness::should_mask_bound(){
                        texture::masked_draw(obj,call)
                    } else if stringify!($name).starts_with("Draw")
                        && (*obj.cast::<Adapter>()).transition.load(Ordering::Relaxed) {
                        scene::draw_snapshot(obj, call)
                    } else {
                        call()
                    };
                    if hr>=0 && stringify!($name).ends_with("UP") {
                        crate::harness::set_stream_source(0,0,0,0);
                    }
                    static COUNT: AtomicU32 = AtomicU32::new(0);
                    let n = COUNT.fetch_add(1, Ordering::Relaxed);
                    if n < 8 || n.is_power_of_two() || hr != 0 {
                        log(format_args!("{}\t{n}\t{:x?}\t{hr:x}", stringify!($name), [$($arg),+]));
                    }
                    hr
                }
            }
        )+
        fn device_table() -> Slots {
            let mut t = forwarding_table();
            $(t[index!(IDirect3DDevice9_Vtbl, $name)] = $name as *const () as usize;)+
            t
        }
    };
    (@arg $arg:ident $kind:ident) => { $kind($arg as _) };
    (@arg $arg:ident) => { $arg as _ };
}

unsafe fn attach(obj: Object, parent: Object) -> Object {
    static DEV: OnceLock<Slots> = OnceLock::new();
    let table = DEV.get_or_init(|| {
        let mut t = device_table();
        t[index!(IDirect3DDevice9_Vtbl, TestCooperativeLevel)] = cooperative as *const () as usize;
        t[index!(IDirect3DDevice9_Vtbl, GetDirect3D)] = get_parent as *const () as usize;
        t[index!(IDirect3DDevice9_Vtbl, Reset)] = reset as *const () as usize;
        t[index!(IDirect3DDevice9_Vtbl, Present)] = present_frame as *const () as usize;
        t[index!(IDirect3DDevice9_Vtbl, CreateTexture)] =
            texture::create_texture as *const () as usize;
        t[index!(IDirect3DDevice9_Vtbl, CreateVertexBuffer)] = create_vb as *const () as usize;
        t[index!(IDirect3DDevice9_Vtbl, SetStreamSource)] = stream_source as *const () as usize;
        t[index!(IDirect3DDevice9_Vtbl, SetRenderState)] = render_state as *const () as usize;
        t[index!(IDirect3DDevice9_Vtbl, SetVertexDeclaration)] = vertex_decl as *const () as usize;
        t[index!(IDirect3DDevice9_Vtbl, SetFVF)] = set_fvf as *const () as usize;
        t[index!(IDirect3DDevice9_Vtbl, SetTexture)] = texture::bind as *const () as usize;
        t[index!(IDirect3DDevice9_Vtbl, SetViewport)] = viewport as *const () as usize;
        t[index!(IDirect3DDevice9_Vtbl, GetViewport)] = get_viewport as *const () as usize;
        t[index!(IDirect3DDevice9_Vtbl, SetScissorRect)] = scissor as *const () as usize;
        t[index!(IDirect3DDevice9_Vtbl, SetTransform)] = transform as *const () as usize;
        t
    });
    unsafe { wrap(obj, parent, table, None) }
}

methods! {
    CreateRenderTarget(w, h, format: D3DFORMAT, multi: D3DMULTISAMPLE_TYPE, quality, lockable: BOOL, out, shared),
    GetRenderTargetData(src, dst),
    StretchRect(src, srect, dst, drect, filter: D3DTEXTUREFILTERTYPE),
    SetRenderTarget(index, surface),
    DrawPrimitive(kind: D3DPRIMITIVETYPE, start, count),
    DrawIndexedPrimitive(kind: D3DPRIMITIVETYPE, base, min, vertices, start, count),
    DrawPrimitiveUP(kind: D3DPRIMITIVETYPE, count, data, stride),
    DrawIndexedPrimitiveUP(kind: D3DPRIMITIVETYPE, min, vertices, count, indices, format: D3DFORMAT, data, stride)
}

#[cfg(test)]
#[path = "fixture.rs"]
mod fixture;

#[cfg(test)]
fn fake_table() -> Slots {
    // SDK vtables contain non-null function pointers, including unused slots.
    unsafe extern "system" fn unused() {
        unreachable!()
    }
    [unused as *const () as usize; SLOT_COUNT]
}

#[test]
fn vertex_buffer_identity_and_lifetime() {
    static DROPS: AtomicU32 = AtomicU32::new(0);
    unsafe extern "system" fn drop_native(_: Object) -> u32 {
        DROPS.fetch_add(1, Ordering::Relaxed);
        0
    }
    static FIXTURE: OnceLock<Slots> = OnceLock::new();
    let mut native = fake_table();
    native[index!(IUnknown_Vtbl, Release)] = drop_native as *const () as usize;
    let mut device = native.as_ptr();
    let mut buffer = native.as_ptr();
    unsafe {
        let owner = attach(&mut device, std::ptr::null_mut());
        let vb = wrap_full(
            &mut buffer,
            owner,
            FIXTURE.get_or_init(forwarding_table),
            None,
            Some(VbShadow {
                size: 32,
                locked: None,
            }),
        );
        assert_eq!(release(owner), 1);
        let mut out = std::ptr::null_mut();
        for iid in [
            IUnknown::IID,
            IDirect3DResource9::IID,
            IDirect3DVertexBuffer9::IID,
        ] {
            assert_eq!(query(vb, &iid, &mut out), 0);
            assert_eq!(out, vb);
            assert_eq!(release(out), 1);
        }
        assert_eq!(
            query(vb, &IDirect3DTexture9::IID, &mut out),
            E_NOINTERFACE.0
        );
        assert!(out.is_null());
        assert_eq!(get_parent(vb, &mut out), 0);
        assert_eq!(out, owner);
        assert_eq!(release(out), 1);
        assert_eq!(release(vb), 0);
        assert_eq!(DROPS.load(Ordering::Relaxed), 2);
    }
}
