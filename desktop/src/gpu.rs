//! Decodes frames on the graphics card and shares them as ordinary BGRA textures.

use crate::Res;
use crate::settings::View;
use crate::share::{Share, TEXTURES, Times};
use crate::stats::qpc;
use std::ffi::c_void;
use std::sync::atomic::Ordering::{Relaxed, SeqCst};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::{BOOL, Interface, PCSTR, s};

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Picture {
    texture: *mut c_void,
    slice: u32,
    width: u32,
    height: u32,
    bt601: u32,
    full_range: u32,
}

unsafe extern "C" {
    fn phonecam_decoder_new(device: *mut c_void, hevc: i32) -> *mut c_void;
    fn phonecam_decoder_free(decoder: *mut c_void);
    fn phonecam_decode(decoder: *mut c_void, data: *mut u8, size: i32, out: *mut Picture) -> i32;
}

/// FFmpeg reads a little past the end of its input.
const PADDING: usize = 64;

const SHADER: &str = "
Texture2DArray<float> luma : register(t0);
Texture2DArray<float2> chroma : register(t1);
SamplerState smooth : register(s0);
cbuffer Picture : register(b0) {
    float4 to_rgb[3];
    float4 source[2]; // rows from an output pixel to a source pixel, then the texture's size
};

float4 vs(uint i : SV_VertexID) : SV_Position {
    return float4(i == 2 ? 3 : -1, i == 1 ? 3 : -1, 0, 1); // clockwise, or it is culled
}
float4 ps(float4 at : SV_Position) : SV_Target {
    float3 here = float3(at.xy, 1);
    float2 from = float2(dot(source[0].xyz, here), dot(source[1].xyz, here));
    float2 size = float2(source[0].w, source[1].w);
    float4 yuv = float4(luma.Load(int4(from, 0, 0)),
                        chroma.SampleLevel(smooth, float3(from / size, 0), 0), 1);
    return float4(dot(to_rgb[0], yuv), dot(to_rgb[1], yuv), dot(to_rgb[2], yuv), 1);
}";

/// Rows that turn (y, u, v, 1) into red, green and blue.
fn colour_matrix(bt601: bool, full_range: bool) -> [[f32; 4]; 3] {
    let (kr, kb) = if bt601 {
        (0.299, 0.114)
    } else {
        (0.2126, 0.0722)
    };
    let kg = 1.0 - kr - kb;
    let (scale, black, chroma) = if full_range {
        (1.0, 0.0, 1.0)
    } else {
        (255.0 / 219.0, 16.0 / 255.0, 255.0 / 224.0)
    };
    let half = 128.0 / 255.0;
    let (rv, bu) = (2.0 * (1.0 - kr) * chroma, 2.0 * (1.0 - kb) * chroma);
    let (gu, gv) = (-bu * kb / kg, -rv * kr / kg);
    [(0.0, rv), (gu, gv), (bu, 0.0)]
        .map(|(u, v)| [scale, u, v, -scale * black - half * (u + v)].map(|x: f64| x as f32))
}

struct Decoder(*mut c_void);

impl Drop for Decoder {
    fn drop(&mut self) {
        unsafe { phonecam_decoder_free(self.0) }
    }
}

struct Targets {
    textures: Vec<(ID3D11Texture2D, ID3D11RenderTargetView)>,
    size: (u32, u32),
    /// The last published frame's id.
    id: i64,
}

pub struct Gpu {
    decoder: Option<(Decoder, bool)>,
    /// The decoder's newest picture. It keeps that until the next decode call.
    picture: Option<Picture>,
    /// For the cut picture that everyone gets, and for the whole one that only the app shows.
    targets: [Option<Targets>; 2],
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    colour: ID3D11Buffer,
    done: ID3D11Query,
    pub adapter: i64,
}

/// A D3D11 device on the graphics card with this LUID, or on the default one for 0.
pub fn create_device(adapter: i64) -> Res<(ID3D11Device, ID3D11DeviceContext, i64)> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        let chosen = (0..)
            .map_while(|i| factory.EnumAdapters1(i).ok())
            .find(|a| adapter != 0 && a.GetDesc1().is_ok_and(|d| luid(d.AdapterLuid) == adapter));
        let (mut device, mut context) = (None, None);
        D3D11CreateDevice(
            chosen
                .as_ref()
                .map(|a| a.cast::<IDXGIAdapter>())
                .transpose()?
                .as_ref(),
            if chosen.is_some() {
                D3D_DRIVER_TYPE_UNKNOWN
            } else {
                D3D_DRIVER_TYPE_HARDWARE
            },
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )?;
        let device: ID3D11Device = device.ok_or("no D3D11 device")?;
        let used = device.cast::<IDXGIDevice>()?.GetAdapter()?.GetDesc()?;
        Ok((
            device,
            context.ok_or("no D3D11 context")?,
            luid(used.AdapterLuid),
        ))
    }
}

fn luid(l: LUID) -> i64 {
    (l.HighPart as i64) << 32 | l.LowPart as i64
}

pub(crate) fn compile(shader: &str, entry: PCSTR, target: PCSTR) -> Res<ID3DBlob> {
    let (mut code, mut errors) = (None, None);
    unsafe {
        let source = shader.as_ptr().cast();
        let result = D3DCompile(
            source,
            shader.len(),
            None,
            None,
            None,
            entry,
            target,
            0,
            0,
            &mut code,
            Some(&mut errors),
        );
        if let (Err(e), Some(text)) = (&result, &errors) {
            let text = std::slice::from_raw_parts(
                text.GetBufferPointer().cast::<u8>(),
                text.GetBufferSize(),
            );
            return Err(format!("{e}: {}", String::from_utf8_lossy(text)).into());
        }
        result?;
    }
    code.ok_or_else(|| "no shader code".into())
}

pub(crate) fn bytes(blob: &ID3DBlob) -> &[u8] {
    unsafe { std::slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize()) }
}

impl Gpu {
    pub fn new(adapter: i64) -> Res<Self> {
        let (device, context, adapter) = create_device(adapter)?;
        unsafe {
            // FFmpeg expects this when it is given a device.
            let _ = context
                .cast::<ID3D11Multithread>()?
                .SetMultithreadProtected(true);
            let (mut vs, mut ps, mut sampler, mut colour, mut done) =
                (None, None, None, None, None);
            device.CreateVertexShader(
                bytes(&compile(SHADER, s!("vs"), s!("vs_5_0"))?),
                None,
                Some(&mut vs),
            )?;
            device.CreatePixelShader(
                bytes(&compile(SHADER, s!("ps"), s!("ps_5_0"))?),
                None,
                Some(&mut ps),
            )?;
            device.CreateSamplerState(
                &D3D11_SAMPLER_DESC {
                    Filter: D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT,
                    AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    ..Default::default()
                },
                Some(&mut sampler),
            )?;
            device.CreateBuffer(
                &D3D11_BUFFER_DESC {
                    ByteWidth: 80,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut colour),
            )?;
            device.CreateQuery(
                &D3D11_QUERY_DESC {
                    Query: D3D11_QUERY_EVENT,
                    MiscFlags: 0,
                },
                Some(&mut done),
            )?;
            // Nothing else draws with this context, so this is set once.
            context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            context.VSSetShader(vs.as_ref(), None);
            context.PSSetShader(ps.as_ref(), None);
            context.PSSetSamplers(0, Some(&[sampler]));
            context.PSSetConstantBuffers(0, Some(std::slice::from_ref(&colour)));
            Ok(Self {
                decoder: None,
                picture: None,
                targets: [None, None],
                device,
                context,
                colour: colour.ok_or("no buffer")?,
                done: done.ok_or("no query")?,
                adapter,
            })
        }
    }

    /// Decodes one frame and publishes it. `Ok(false)` means the decoder kept it back.
    /// After an error, continue with a keyframe.
    pub fn show(
        &mut self,
        mut data: Vec<u8>,
        hevc: bool,
        view: View,
        share: &Share,
        t: Times,
    ) -> Res<bool> {
        let size = i32::try_from(data.len())?;
        data.resize(data.len() + PADDING, 0);
        self.picture = None;
        if self.decoder.as_ref().is_none_or(|d| d.1 != hevc) {
            self.decoder = None;
            let new = unsafe { phonecam_decoder_new(self.device.as_raw(), hevc as i32) };
            if new.is_null() {
                return Err("the video decoder didn't start".into());
            }
            self.decoder = Some((Decoder(new), hevc));
        }
        let decoder = self.decoder.as_ref().unwrap().0.0;
        let mut picture = Picture::default();
        match unsafe { phonecam_decode(decoder, data.as_mut_ptr(), size, &mut picture) } {
            1 => {}
            0 => return Ok(false),
            error => {
                self.decoder = None;
                return Err(format!("the graphics card couldn't decode a frame ({error})").into());
            }
        }
        self.picture = Some(picture);
        self.convert(0, view, share, t)?;
        Ok(true)
    }

    /// Publishes the newest picture once more, without its cut. None stops that.
    pub fn show_whole(&mut self, view: Option<View>, share: &Share) -> Res<()> {
        let Some(view) = view else {
            if self.targets[1].take().is_some() {
                share.latest.store(0, SeqCst);
            }
            return Ok(());
        };
        let whole = View {
            crop: [0; 4],
            aspect: None,
            ..view
        };
        self.convert(1, whole, share, Times::default())
    }

    fn convert(&mut self, to: usize, view: View, share: &Share, mut t: Times) -> Res<()> {
        let p = self.picture.ok_or("no picture")?;
        let (size, [x, y]) = view.map(p.width, p.height);
        if self.targets[to].as_ref().is_none_or(|x| x.size != size) {
            self.targets[to] = Some(self.new_targets(share, size)?);
        }
        let targets = self.targets[to].as_mut().unwrap();
        unsafe {
            // SAFETY: the decoder keeps its picture until the next decode call.
            let source = ID3D11Texture2D::from_raw_borrowed(&p.texture).ok_or("no picture")?;
            let view = |format| -> Res<Option<ID3D11ShaderResourceView>> {
                let desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
                    Format: format,
                    ViewDimension: D3D11_SRV_DIMENSION_TEXTURE2DARRAY,
                    Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
                        Texture2DArray: D3D11_TEX2D_ARRAY_SRV {
                            MostDetailedMip: 0,
                            MipLevels: 1,
                            FirstArraySlice: p.slice,
                            ArraySize: 1,
                        },
                    },
                };
                let mut out = None;
                self.device
                    .CreateShaderResourceView(source, Some(&desc), Some(&mut out))?;
                Ok(out)
            };
            let views = [view(DXGI_FORMAT_R8_UNORM)?, view(DXGI_FORMAT_R8G8_UNORM)?];
            // The decoder's texture is padded, so the chroma position uses its full size.
            let mut full = D3D11_TEXTURE2D_DESC::default();
            source.GetDesc(&mut full);
            let [r, g, b] = colour_matrix(p.bt601 != 0, p.full_range != 0);
            let x = [x[0], x[1], x[2], full.Width as f32];
            let y = [y[0], y[1], y[2], full.Height as f32];
            let colour = [r, g, b, x, y];

            targets.id += 1;
            let target = &targets.textures[targets.id as u32 as usize % TEXTURES].1;
            let c = &self.context;
            c.UpdateSubresource(&self.colour, 0, None, colour.as_ptr().cast(), 0, 0);
            c.RSSetViewports(Some(&[D3D11_VIEWPORT {
                Width: size.0 as f32,
                Height: size.1 as f32,
                MaxDepth: 1.0,
                ..Default::default()
            }]));
            c.OMSetRenderTargets(Some(&[Some(target.clone())]), None);
            c.PSSetShaderResources(0, Some(&views));
            c.Draw(3, 0);
            c.PSSetShaderResources(0, Some(&[None, None]));
            c.OMSetRenderTargets(None, None);
            // OBS may use the texture as soon as it is published, so finish it first.
            c.End(&self.done);
            c.Flush();
            let mut finished = BOOL(0);
            let start = qpc();
            while !finished.as_bool() {
                let out = Some((&raw mut finished).cast());
                // S_FALSE, "not yet", also counts as Ok and leaves `finished` alone.
                c.GetData(&self.done, out, size_of::<BOOL>() as u32, 0)?;
                if !finished.as_bool() {
                    if (qpc() - start) as f64 > 1000.0 * crate::stats::qpc_per_ms() {
                        return Err("the graphics card stopped answering".into());
                    }
                    std::thread::yield_now();
                }
            }
        }
        t.ready = qpc();
        share.publish(targets.id, t);
        Ok(())
    }

    fn new_targets(&self, share: &Share, (width, height): (u32, u32)) -> Res<Targets> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            // Typeless, so OBS can also read it as sRGB; it would otherwise apply gamma twice.
            Format: DXGI_FORMAT_B8G8R8A8_TYPELESS,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BindFlags: (D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).0 as u32,
            MiscFlags: D3D11_RESOURCE_MISC_SHARED.0 as u32,
            ..Default::default()
        };
        let target = D3D11_RENDER_TARGET_VIEW_DESC {
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            ViewDimension: D3D11_RTV_DIMENSION_TEXTURE2D,
            ..Default::default()
        };
        let mut handles = [0; TEXTURES];
        let mut textures = vec![];
        for handle in &mut handles {
            let (mut texture, mut view) = (None, None);
            unsafe {
                self.device
                    .CreateTexture2D(&desc, None, Some(&mut texture))?;
                let texture: ID3D11Texture2D = texture.ok_or("no texture")?;
                self.device
                    .CreateRenderTargetView(&texture, Some(&target), Some(&mut view))?;
                *handle = texture.cast::<IDXGIResource>()?.GetSharedHandle()?.0 as usize as u32;
                textures.push((texture, view.ok_or("no target")?));
            }
        }
        Ok(Targets {
            textures,
            size: (width, height),
            id: share.replace_textures(handles, width, height),
        })
    }
}

/// Copies shared pictures back to memory, for tests and measurements.
pub struct Reader {
    context: ID3D11DeviceContext,
    textures: Vec<ID3D11Texture2D>,
    copy: ID3D11Texture2D,
    size: (usize, usize),
}

impl Reader {
    pub fn open(share: &Share) -> Res<Self> {
        unsafe {
            let (device, context, _) = create_device(share.obs_adapter.load(Relaxed))?;
            let mut textures = vec![];
            for handle in &share.textures {
                let mut texture = None;
                let handle = HANDLE(handle.load(Relaxed) as usize as *mut _);
                device.OpenSharedResource(handle, &mut texture)?;
                textures.push(texture.ok_or("no shared texture")?);
            }
            let first: &ID3D11Texture2D = &textures[0];
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            first.GetDesc(&mut desc);
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.MiscFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            let mut copy = None;
            device.CreateTexture2D(&desc, None, Some(&mut copy))?;
            Ok(Self {
                context,
                textures,
                copy: copy.ok_or("no texture")?,
                size: (desc.Width as usize, desc.Height as usize),
            })
        }
    }

    /// Width, height and tightly packed BGRA pixels of a published frame.
    pub fn read(&mut self, id: i64) -> Res<(usize, usize, Vec<u8>)> {
        let (w, h) = self.size;
        let mut map = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            let texture = &self.textures[id as u32 as usize % TEXTURES];
            self.context.CopyResource(&self.copy, texture);
            self.context
                .Map(&self.copy, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            let row = map.RowPitch as usize;
            let all = std::slice::from_raw_parts(map.pData.cast::<u8>(), row * h);
            let pixels = all.chunks(row).flat_map(|r| &r[..w * 4]).copied().collect();
            self.context.Unmap(&self.copy, 0);
            Ok((w, h, pixels))
        }
    }
}

#[test]
fn colours() {
    for (bt601, full) in [(false, false), (true, false), (true, true)] {
        let m = colour_matrix(bt601, full);
        let rgb = |y: f32, u: f32, v: f32| {
            let yuv = [y / 255.0, u / 255.0, v / 255.0, 1.0];
            m.map(|row| row.iter().zip(yuv).map(|(a, b)| a * b).sum::<f32>())
        };
        let (black, white) = if full { (0.0, 255.0) } else { (16.0, 235.0) };
        for (y, want) in [(black, 0.0), (white, 1.0)] {
            assert!(rgb(y, 128.0, 128.0).iter().all(|c| (c - want).abs() < 0.01));
        }
    }
    // Pure red in BT.709 limited range.
    let red = [63.0f32, 102.0, 240.0].map(|x| x / 255.0);
    let m = colour_matrix(false, false);
    let got = m.map(|r| r[0] * red[0] + r[1] * red[1] + r[2] * red[2] + r[3]);
    assert!(
        (got[0] - 1.0).abs() < 0.01 && got[1].abs() < 0.01 && got[2].abs() < 0.01,
        "{got:?}"
    );
}
