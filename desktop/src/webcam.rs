//! Windows 11's virtual webcam: registers it while it is switched on, and gives it pictures
//! while a program uses it. vcam/ holds the other half, which runs inside Windows.

use crate::engine::{About, Engine, Webcam};
use crate::gpu::{bytes, compile, create_device};
use crate::share::{Share, TEXTURES};
use crate::stats::qpc_per_ms;
use crate::{Res, frames};
use std::sync::atomic::Ordering::*;
use std::time::Duration;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::*;
use windows::core::{HRESULT, HSTRING, Interface, PCWSTR, s, w};

/// Runs until the engine stops. The engine wakes it for every new picture.
pub fn run(engine: &Engine, share: &Share) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let _ = MFStartup(MF_VERSION, MFSTARTUP_LITE);
    }
    let mut camera: Option<Camera> = None;
    let mut frames = None;
    let mut converter: Option<(i64, Res<Converter>)> = None;
    let mut last = 0;
    let mut said = Webcam::Off;
    while !engine.stop.load(Relaxed) {
        std::thread::park_timeout(Duration::from_millis(100));
        let on = engine.settings.lock().unwrap().webcam;
        let state = match (on, &camera) {
            (false, _) => {
                (camera, frames, converter) = (None, None, None);
                Webcam::Off
            }
            (true, Some(_)) => Webcam::On,
            // Until it is switched off, or the user tries again.
            (true, None)
                if matches!(said, Webcam::Failed(_))
                    && !engine.retry_webcam.swap(false, Relaxed) =>
            {
                continue;
            }
            (true, None) if said != Webcam::Starting => Webcam::Starting,
            (true, None) => match Camera::start() {
                Ok(started) => {
                    camera = Some(started);
                    Webcam::On
                }
                Err(e) => Webcam::Failed(e.to_string()),
            },
        };
        if state != said {
            said = state.clone();
            engine.change(|status| status.webcam = state);
        }
        if camera.is_none() {
            continue;
        }
        if frames.is_none() {
            frames = frames::Frames::open().ok();
        }
        let Some(size) = frames
            .as_ref()
            .and_then(|f| f.wanted((1000.0 * qpc_per_ms()) as i64))
        else {
            converter = None; // nobody is watching, so free the graphics memory
            continue;
        };
        let id = share.latest.load(Acquire);
        if id == 0 || id == last {
            continue;
        }
        last = id;
        if converter
            .as_ref()
            .is_none_or(|(change, _)| *change != id >> 32)
        {
            converter = Some((id >> 32, Converter::new(share)));
        }
        let result = match &mut converter.as_mut().unwrap().1 {
            Ok(c) => c.convert(id, size, frames.as_ref().unwrap()),
            Err(_) => continue, // reported below when it was made
        };
        if let Err(e) = result {
            engine.change(|status| status.problem = Some((About::Webcam, e.to_string())));
            converter = Some((id >> 32, Err(e)));
        }
    }
}

/// Reasons that tell the user what to do; Windows gives all others.
pub const NEEDS_11: &str = "It needs Windows 11. On Windows 10, use OBS's Virtual Camera.";
pub const MISSING: &str = "Its files are missing. Run the PhoneCam installer again.";

struct Camera(IMFVirtualCamera);

impl Camera {
    fn start() -> Res<Self> {
        type Create = unsafe extern "system" fn(
            MFVirtualCameraType,
            MFVirtualCameraLifetime,
            MFVirtualCameraAccess,
            PCWSTR,
            PCWSTR,
            *const windows::core::GUID,
            u32,
            *mut *mut std::ffi::c_void,
        ) -> HRESULT;
        unsafe {
            // Looked up by hand: Windows 10 lacks it, and the app must still start there.
            let create = GetProcAddress(
                LoadLibraryW(w!("mfsensorgroup.dll"))?,
                s!("MFCreateVirtualCamera"),
            )
            .ok_or(NEEDS_11)?;
            let create: Create = std::mem::transmute(create);
            let class = HSTRING::from(format!("{{{:?}}}", frames::CLASS));
            let mut raw = std::ptr::null_mut();
            create(
                MFVirtualCameraType_SoftwareCameraSource,
                MFVirtualCameraLifetime_Session,
                MFVirtualCameraAccess_CurrentUser,
                w!("PhoneCam"),
                PCWSTR(class.as_ptr()),
                std::ptr::null(),
                0,
                &mut raw,
            )
            .ok()?;
            let camera = Self(IMFVirtualCamera::from_raw(raw));
            camera.0.Start(None).map_err(|e| {
                if e.code() == REGDB_E_CLASSNOTREG {
                    MISSING.to_string()
                } else {
                    e.to_string()
                }
            })?;
            Ok(camera)
        }
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        unsafe {
            let _ = self.0.Remove();
            let _ = self.0.Shutdown();
        }
    }
}

const SHADER: &str = "
Texture2D<float4> picture : register(t0);
SamplerState smooth : register(s0);
struct Out { float4 at : SV_Position; float2 uv : TEXCOORD; };

Out vs(uint i : SV_VertexID) {
    Out o;
    o.uv = float2(i == 2 ? 2 : 0, i == 1 ? 2 : 0);
    o.at = float4(o.uv.x * 2 - 1, o.uv.y * 2 - 1, 0, 1); // clockwise, or it is culled
    o.uv.y = 1 - o.uv.y;
    return o;
}
float luma(Out i) : SV_Target {
    return 16.0 / 255 + dot(picture.Sample(smooth, i.uv).rgb, float3(0.1826, 0.6142, 0.0620));
}
float2 chroma(Out i) : SV_Target {
    float3 c = picture.Sample(smooth, i.uv).rgb;
    return 128.0 / 255 + float2(dot(c, float3(-0.1006, -0.3386, 0.4392)),
                                dot(c, float3(0.4392, -0.3989, -0.0403)));
}";

struct Plane {
    shader: ID3D11PixelShader,
    texture: ID3D11Texture2D,
    target: ID3D11RenderTargetView,
    copy: ID3D11Texture2D,
    /// Bytes per pixel, and how much smaller the plane is.
    step: u32,
}

/// Turns shared pictures into the NV12 that programs expect from a webcam, on the graphics card.
struct Converter {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    pictures: Vec<ID3D11ShaderResourceView>,
    size: (u32, u32),
    planes: Option<((u32, u32), [Plane; 2])>,
}

/// Where a `from` picture lies inside `to` without being stretched: x, y, width, height.
fn fit(from: (u32, u32), to: (u32, u32)) -> (u32, u32, u32, u32) {
    let scale = (to.0 as f64 / from.0 as f64).min(to.1 as f64 / from.1 as f64);
    // Multiples of 4 keep the half-size colour plane exactly in place.
    let size = |v: u32, max: u32| {
        ((v as f64 * scale) as u32)
            .div_ceil(4)
            .saturating_mul(4)
            .min(max)
    };
    let (w, h) = (size(from.0, to.0), size(from.1, to.1));
    ((to.0 - w) / 4 * 2, (to.1 - h) / 4 * 2, w, h)
}

impl Converter {
    fn new(share: &Share) -> Res<Self> {
        let (device, context, _) = create_device(share.obs_adapter.load(Relaxed))?;
        let mut pictures = vec![];
        let (mut vs, mut sampler) = (None, None);
        unsafe {
            for handle in &share.textures {
                let mut texture: Option<ID3D11Texture2D> = None;
                let handle = HANDLE(handle.load(Relaxed) as usize as *mut _);
                device.OpenSharedResource(handle, &mut texture)?;
                pictures.push(shared_view(&device, &texture.ok_or("no shared texture")?)?);
            }
            let code = compile(SHADER, s!("vs"), s!("vs_5_0"))?;
            device.CreateVertexShader(bytes(&code), None, Some(&mut vs))?;
            let smooth = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                ..Default::default()
            };
            device.CreateSamplerState(&smooth, Some(&mut sampler))?;
            context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            context.VSSetShader(vs.as_ref(), None);
            context.PSSetSamplers(0, Some(&[sampler]));
        }
        Ok(Self {
            device,
            context,
            pictures,
            size: (share.width.load(Relaxed), share.height.load(Relaxed)),
            planes: None,
        })
    }

    fn plane(&self, (width, height): (u32, u32), chroma: bool) -> Res<Plane> {
        let (entry, format, step) = if chroma {
            (s!("chroma"), DXGI_FORMAT_R8G8_UNORM, 2)
        } else {
            (s!("luma"), DXGI_FORMAT_R8_UNORM, 1)
        };
        let mut desc = D3D11_TEXTURE2D_DESC {
            Width: width / step,
            Height: height / step,
            MipLevels: 1,
            ArraySize: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..Default::default()
        };
        let (mut shader, mut texture, mut target, mut copy) = (None, None, None, None);
        unsafe {
            let code = compile(SHADER, entry, s!("ps_5_0"))?;
            self.device
                .CreatePixelShader(bytes(&code), None, Some(&mut shader))?;
            self.device
                .CreateTexture2D(&desc, None, Some(&mut texture))?;
            let texture = texture.ok_or("no texture")?;
            self.device
                .CreateRenderTargetView(&texture, None, Some(&mut target))?;
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            self.device.CreateTexture2D(&desc, None, Some(&mut copy))?;
            Ok(Plane {
                shader: shader.ok_or("no shader")?,
                texture,
                target: target.ok_or("no target")?,
                copy: copy.ok_or("no texture")?,
                step,
            })
        }
    }

    fn convert(&mut self, id: i64, size: (u32, u32), out: &frames::Frames) -> Res<()> {
        if self.planes.as_ref().is_none_or(|p| p.0 != size) {
            self.planes = Some((size, [self.plane(size, false)?, self.plane(size, true)?]));
        }
        let planes = &self.planes.as_ref().unwrap().1;
        let picture = self.pictures[id as u32 as usize % TEXTURES].clone();
        let (x, y, w, h) = fit(self.size, size);
        let c = &self.context;
        unsafe {
            c.PSSetShaderResources(0, Some(&[Some(picture)]));
            for p in planes {
                // Black in video terms; it shows around pictures of another shape.
                let black = if p.step == 1 { 16.0 } else { 128.0 } / 255.0;
                c.ClearRenderTargetView(&p.target, &[black; 4]);
                let part = |v: u32| (v / p.step) as f32;
                c.RSSetViewports(Some(&[D3D11_VIEWPORT {
                    TopLeftX: part(x),
                    TopLeftY: part(y),
                    Width: part(w),
                    Height: part(h),
                    MaxDepth: 1.0,
                    ..Default::default()
                }]));
                c.OMSetRenderTargets(Some(&[Some(p.target.clone())]), None);
                c.PSSetShader(&p.shader, None);
                c.Draw(3, 0);
                c.CopyResource(&p.copy, &p.texture);
            }
            c.PSSetShaderResources(0, Some(&[None]));
            let mut result = Ok(());
            out.write(size.0, size.1, |mut to| {
                for p in planes {
                    let rows = (size.1 / p.step) as usize;
                    let here;
                    (here, to) = to.split_at_mut(size.0 as usize * rows);
                    let mut map = D3D11_MAPPED_SUBRESOURCE::default();
                    result = c.Map(&p.copy, 0, D3D11_MAP_READ, 0, Some(&mut map));
                    if result.is_err() {
                        return;
                    }
                    let pitch = map.RowPitch as usize;
                    for (n, row) in here.chunks_exact_mut(size.0 as usize).enumerate() {
                        let from = map.pData.cast::<u8>().add(n * pitch);
                        std::ptr::copy_nonoverlapping(from, row.as_mut_ptr(), row.len());
                    }
                    c.Unmap(&p.copy, 0);
                }
            });
            Ok(result?)
        }
    }
}

/// Lets a device draw a shared picture, whose own format has no type.
pub fn shared_view(
    device: &ID3D11Device,
    texture: &ID3D11Texture2D,
) -> Res<ID3D11ShaderResourceView> {
    let desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        ViewDimension: D3D11_SRV_DIMENSION_TEXTURE2D,
        Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D11_TEX2D_SRV {
                MostDetailedMip: 0,
                MipLevels: 1,
            },
        },
    };
    let mut view = None;
    unsafe { device.CreateShaderResourceView(texture, Some(&desc), Some(&mut view))? };
    view.ok_or_else(|| "no view".into())
}

#[test]
fn pictures_keep_their_shape() {
    assert_eq!(fit((1280, 720), (1920, 1080)), (0, 0, 1920, 1080));
    assert_eq!(fit((1920, 1080), (1280, 720)), (0, 0, 1280, 720));
    assert_eq!(fit((720, 1280), (1280, 720)), (436, 0, 408, 720));
    let (x, y, w, h) = fit((1280, 396), (1920, 1080));
    assert!(x == 0 && w == 1920 && y % 2 == 0 && y * 2 + h <= 1080);
}

/// Red, gray and blue bars, 1280x720, through the graphics card into the webcam's memory.
#[test]
fn colours_reach_the_webcam() {
    use crate::{gpu::Gpu, settings::View, share::Times};
    let share = Share::open("Local\\PhoneCam.test3").unwrap();
    let mut gpu = Gpu::new(0).unwrap();
    let clip = include_bytes!("../tests/clip.h264").to_vec();
    gpu.show(clip, false, View::default(), &share, Times::default())
        .unwrap();
    let id = share.latest.load(Acquire);
    let mut converter = Converter::new(&share).unwrap();
    let frames = frames::Frames::create().unwrap();
    for (w, h) in [(1920u32, 1080u32), (1280, 720)] {
        converter.convert(id, (w, h), &frames).unwrap();
        let mut out = vec![0; frames::nv12_bytes(w, h)];
        let second = (1000.0 * qpc_per_ms()) as i64;
        assert!(frames.read(&mut 0, 0, second, (w, h), &mut out));
        let (w, h) = (w as usize, h as usize);
        for (part, want) in [
            (6, [63, 102, 240]),
            (2, [126, 128, 128]),
            (1, [32, 240, 118]),
        ] {
            // The middle of each bar: 1/6, 1/2 and 5/6 of the width.
            let x = if part == 1 { w * 5 / 6 } else { w / part } / 2 * 2;
            let uv = w * h + h / 4 * w + x;
            let got = [out[h / 2 * w + x], out[uv], out[uv + 1]];
            assert!(
                got.iter().zip(want).all(|(a, b)| a.abs_diff(b) < 8),
                "{got:?} instead of {want:?} at {w}x{h}"
            );
        }
    }
}
