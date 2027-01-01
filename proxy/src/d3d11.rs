//! A single dynamic BGRA upload. Only diagnostic captures allocate a staging surface.
use crate::{diag, present::Viewport};
use windows::{
    Win32::{
        Foundation::HWND,
        Graphics::{
            Direct3D::*,
            Direct3D11::*,
            Dxgi::{Common::*, *},
        },
    },
    core::Result,
};
const FORMAT: DXGI_FORMAT = DXGI_FORMAT_B8G8R8A8_UNORM;

pub struct Renderer {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    chain: IDXGISwapChain,
    size: (u32, u32),
    upload: Option<((u32, u32), ID3D11Texture2D)>,
}
fn surface((width, height): (u32, u32)) -> D3D11_TEXTURE2D_DESC {
    D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        Format: FORMAT,
        MipLevels: 1,
        ArraySize: 1,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        ..Default::default()
    }
}
impl Renderer {
    pub fn new(hwnd: usize, size: (u32, u32)) -> Result<Self> {
        unsafe {
            let window = HWND(hwnd as _);
            let create = |effect| {
                let desc = DXGI_SWAP_CHAIN_DESC {
                    BufferDesc: DXGI_MODE_DESC {
                        Width: size.0,
                        Height: size.1,
                        Format: FORMAT,
                        ..Default::default()
                    },
                    SampleDesc: surface(size).SampleDesc,
                    BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                    BufferCount: 2,
                    OutputWindow: window,
                    Windowed: true.into(),
                    SwapEffect: effect,
                    ..Default::default()
                };
                let (mut device, mut chain, mut ctx) = (None, None, None);
                D3D11CreateDeviceAndSwapChain(
                    None,
                    D3D_DRIVER_TYPE_HARDWARE,
                    Default::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&desc),
                    Some(&mut chain),
                    Some(&mut device),
                    None,
                    Some(&mut ctx),
                )?;
                Ok::<_, windows::core::Error>((device.unwrap(), chain.unwrap(), ctx.unwrap()))
            };
            let (device, chain, context) = create(DXGI_SWAP_EFFECT_FLIP_DISCARD)
                .or_else(|_| create(DXGI_SWAP_EFFECT_DISCARD))?;
            let factory: IDXGIFactory = chain.GetParent()?;
            factory.MakeWindowAssociation(
                window,
                DXGI_MWA_NO_ALT_ENTER | DXGI_MWA_NO_WINDOW_CHANGES,
            )?;
            let (mut vs, mut ps, mut sampler) = (None, None, None);
            device.CreateVertexShader(
                include_bytes!(concat!(env!("OUT_DIR"), "/vs.bin")),
                None,
                Some(&mut vs),
            )?;
            device.CreatePixelShader(
                include_bytes!(concat!(env!("OUT_DIR"), "/ps.bin")),
                None,
                Some(&mut ps),
            )?;
            device.CreateSamplerState(
                &D3D11_SAMPLER_DESC {
                    Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                    AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    ComparisonFunc: D3D11_COMPARISON_NEVER,
                    MaxAnisotropy: 1,
                    ..Default::default()
                },
                Some(&mut sampler),
            )?;
            context.VSSetShader(vs.as_ref(), None);
            context.PSSetShader(ps.as_ref(), None);
            context.PSSetSamplers(0, Some(&[sampler]));
            context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            Ok(Self {
                device,
                context,
                chain,
                size,
                upload: None,
            })
        }
    }
    pub fn draw(
        &mut self,
        size: (u32, u32),
        vp: Viewport,
        src: (u32, u32),
        pixels: &[u32],
        pitch: usize,
    ) -> Result<()> {
        unsafe {
            let ctx = &self.context;
            if size != self.size {
                self.chain.ResizeBuffers(
                    0,
                    size.0,
                    size.1,
                    DXGI_FORMAT_UNKNOWN,
                    Default::default(),
                )?;
                self.size = size;
                diag::count("resize_buffers");
            }
            if self.upload.as_ref().map(|a| a.0) != Some(src) {
                let mut tex = None;
                self.device.CreateTexture2D(
                    &D3D11_TEXTURE2D_DESC {
                        Usage: D3D11_USAGE_DYNAMIC,
                        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as _,
                        CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as _,
                        ..surface(src)
                    },
                    None,
                    Some(&mut tex),
                )?;
                let tex = tex.unwrap();
                let mut view = None;
                self.device
                    .CreateShaderResourceView(&tex, None, Some(&mut view))?;
                ctx.PSSetShaderResources(0, Some(&[view]));
                self.upload = Some((src, tex));
            }
            let tex = &self.upload.as_ref().unwrap().1;
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(tex, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))?;
            for (i, row) in pixels.chunks(pitch).take(src.1 as usize).enumerate() {
                std::ptr::copy_nonoverlapping(
                    row[..src.0 as usize].as_ptr(),
                    mapped.pData.byte_add(i * mapped.RowPitch as usize).cast(),
                    src.0 as usize,
                );
            }
            ctx.Unmap(tex, 0);
            let buffer: ID3D11Texture2D = self.chain.GetBuffer(0)?;
            let mut target = None;
            self.device
                .CreateRenderTargetView(&buffer, None, Some(&mut target))?;
            ctx.ClearRenderTargetView(target.as_ref().unwrap(), &[0., 0., 0., 1.]);
            ctx.OMSetRenderTargets(Some(&[target]), None);
            ctx.RSSetViewports(Some(&[D3D11_VIEWPORT {
                TopLeftX: vp.x as _,
                TopLeftY: vp.y as _,
                Width: vp.w as _,
                Height: vp.h as _,
                MaxDepth: 1.,
                ..Default::default()
            }]));
            ctx.Draw(4, 0);
            ctx.OMSetRenderTargets(None, None);
            if let Some(path) = diag::capture_path() {
                match self.readback(&buffer) {
                    Ok(data) => {
                        if aoi_assets::hd::save_frame(
                            &path.with_extension("png"),
                            size.0 as usize,
                            &data,
                        )
                        .is_ok()
                        {
                            let _ = std::fs::remove_file(path);
                        }
                    }
                    Err(e) => crate::trace(format_args!("readback: {e}")),
                }
            }
            self.chain.Present(0, DXGI_PRESENT(0)).ok()
        }
    }
    fn readback(&self, buffer: &ID3D11Texture2D) -> Result<Vec<u32>> {
        unsafe {
            let mut staging = None;
            self.device.CreateTexture2D(
                &D3D11_TEXTURE2D_DESC {
                    Usage: D3D11_USAGE_STAGING,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as _,
                    ..surface(self.size)
                },
                None,
                Some(&mut staging),
            )?;
            let staging = staging.unwrap();
            self.context.CopyResource(&staging, buffer);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            self.context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            let mut out = Vec::with_capacity((self.size.0 * self.size.1) as usize);
            for y in 0..self.size.1 {
                out.extend_from_slice(std::slice::from_raw_parts(
                    map.pData.byte_add((y * map.RowPitch) as usize).cast(),
                    self.size.0 as usize,
                ));
            }
            self.context.Unmap(&staging, 0);
            Ok(out)
        }
    }
}
