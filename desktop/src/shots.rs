//! Not a check by itself: draws the window in many states, to compare it with the design.
//! `PHONECAM_SHOTS=folder cargo test --release shots -- --ignored` writes raw RGBA pictures
//! there; scene.raw in that folder is the 1280x720 picture from the phone.

use crate::Res;
use crate::engine::{About, Engine, Lost, Speed, Status, Test, Webcam};
use crate::gpu::create_device;
use crate::look;
use crate::phones::{self, Phones};
use crate::settings::{CameraInfo, Link, PhoneInfo, Settings};
use crate::share::Share;
use crate::view::{Ask, Panel, Pictures, Sheet};
use egui::{Event, Pos2, Rect, vec2};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;

struct Easel {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
}

impl Easel {
    fn texture(
        &self,
        (w, h): (u32, u32),
        pixels: Option<&[u8]>,
        read: bool,
    ) -> Res<ID3D11Texture2D> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: if read {
                D3D11_USAGE_STAGING
            } else {
                D3D11_USAGE_DEFAULT
            },
            BindFlags: if read {
                0
            } else {
                (D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).0 as u32
            },
            CPUAccessFlags: if read {
                D3D11_CPU_ACCESS_READ.0 as u32
            } else {
                0
            },
            MiscFlags: 0,
        };
        let data = pixels.map(|p| D3D11_SUBRESOURCE_DATA {
            pSysMem: p.as_ptr().cast(),
            SysMemPitch: w * 4,
            SysMemSlicePitch: 0,
        });
        let mut out = None;
        let from = data.as_ref().map(|d| d as *const _);
        unsafe { self.device.CreateTexture2D(&desc, from, Some(&mut out))? };
        Ok(out.ok_or("no texture")?)
    }
}

type Change<'a> = &'a dyn Fn(&mut Status, &mut Settings, &mut Panel);

/// Draws one state for `seconds`, with the pointer or keys in `events` after the first frame.
fn shot(
    folder: &str,
    name: &str,
    size: (u32, u32),
    dark: bool,
    seconds: f64,
    events: &[Event],
    change: Change,
) -> Res<()> {
    let (device, context, _) = create_device(0)?;
    let easel = Easel { device, context };
    let mut renderer = egui_directx11::Renderer::new(&easel.device)?;
    let scene = std::fs::read(format!("{folder}/scene.raw"))?;
    let scene = easel.texture((1280, 720), Some(&scene), false)?;
    let mut view = None;
    unsafe {
        easel
            .device
            .CreateShaderResourceView(&scene, None, Some(&mut view))?
    };
    let picture = (
        renderer.register_user_texture(view.unwrap()),
        vec2(1280.0, 720.0),
    );

    let mut settings = Settings {
        webcam: true,
        ..Default::default()
    };
    let mut status = Status {
        phone: Some([10, 0, 0, 2].into()),
        info: PhoneInfo {
            name: "SM-A217F".into(),
            hevc: true,
            now: "1280x720@30".into(),
            cameras: ["Back camera", "Front camera"]
                .iter()
                .map(|name| CameraInfo {
                    id: name.to_string(),
                    name: name.to_string(),
                    torch: true,
                    zoom: (1.0, 8.0),
                    brightness: (-20, 20),
                    modes: vec!["1280x720@30".into(), "1920x1080@30".into()],
                })
                .collect(),
            error: String::new(),
            id: "a1".into(),
            plugged: false,
        },
        speed: Some(speed([34.0, 2.2, 3.1, 8.4], true)),
        webcam: Webcam::On,
        ..Default::default()
    };
    let share = Share::open("Local\\PhoneCam.shots")?;
    let engine = Engine::idle(share, settings.clone(), phones(), |_| {})?;
    let mut panel = Panel::new(Arc::new(engine), false, false)?;
    change(&mut status, &mut settings, &mut panel);
    let pictures = Pictures {
        cut: status.speed.is_some().then_some(picture),
        whole: status.speed.is_some().then_some(picture),
    };
    *panel.engine.status.lock().unwrap() = status;
    *panel.engine.settings.lock().unwrap() = settings;

    let ctx = egui::Context::default();
    look::apply(&ctx, false);
    ctx.set_theme(if dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    });
    let target = easel.texture(size, None, false)?;
    let mut to = None;
    unsafe {
        easel
            .device
            .CreateRenderTargetView(&target, None, Some(&mut to))?
    };
    let to = to.unwrap();
    let frames = (seconds * 30.0) as usize;
    let start = Instant::now();
    for i in 0..=frames {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                vec2(size.0 as f32, size.1 as f32),
            )),
            time: Some(i as f64 / 30.0),
            // One at a time, so a press and its release are not one moment.
            events: events.get(i.wrapping_sub(3)).cloned().into_iter().collect(),
            ..Default::default()
        };
        let output = ctx.run_ui(input, |ui| panel.show(ui, pictures));
        let (shapes, _, _) = egui_directx11::split_output(output);
        unsafe { easel.context.ClearRenderTargetView(&to, &[0.0; 4]) };
        renderer.render(&easel.context, &to, &ctx, shapes)?;
    }
    println!(
        "{name}: {:.2} ms a frame",
        start.elapsed().as_secs_f64() * 1000.0 / (frames + 1) as f64
    );
    let copy = easel.texture(size, None, true)?;
    let mut map = D3D11_MAPPED_SUBRESOURCE::default();
    let (w, h) = (size.0 as usize, size.1 as usize);
    let pixels: Vec<u8> = unsafe {
        easel.context.CopyResource(&copy, &target);
        easel
            .context
            .Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
        let row = map.RowPitch as usize;
        let all = std::slice::from_raw_parts(map.pData.cast::<u8>(), row * h);
        all.chunks(row).flat_map(|r| &r[..w * 4]).copied().collect()
    };
    let theme = if dark { "dark" } else { "light" };
    std::fs::write(format!("{folder}/{name}-{theme}-{w}x{h}.rgba"), pixels)?;
    Ok(())
}

fn speed([phone, link, pc, obs]: [f64; 4], with_obs: bool) -> Speed {
    let total = phone + link + pc + obs;
    Speed {
        fps: 30.0,
        mbps: 7.9,
        phone: Some(phone),
        link: Some(link),
        pc: Some(pc),
        obs: with_obs.then_some(obs),
        total: with_obs.then_some(total),
        total_p95: with_obs.then_some(total + 8.0),
        dropped: 2,
        held: 0,
    }
}

/// Three phones, used just now, a day ago and long ago.
fn phones() -> Phones {
    let (mut phones, now) = (Phones::new(), phones::now());
    let used = [
        ("Pixel 7a", 40 * 86400, false),
        ("Galaxy A57", 86400, true),
        ("SM-A217F", 0, false),
    ];
    for (name, ago, cable) in used {
        let key = phones.next;
        phones.used(key, cable, now - ago);
        phones.named(key, name, name);
    }
    phones
}

fn gone(s: &mut Status) {
    (s.phone, s.speed) = (None, None);
    s.info = PhoneInfo::default();
}

fn click(at: (f32, f32)) -> Vec<Event> {
    let pos = Pos2::from(at);
    let button = |pressed| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    vec![Event::PointerMoved(pos), button(true), button(false)]
}

#[test]
#[ignore]
fn shots() -> Res<()> {
    let folder = std::env::var("PHONECAM_SHOTS")?;
    let cable = |internet| crate::net::Cable { index: 0, internet };
    let sheet = |sheet| move |_: &mut Status, _: &mut Settings, p: &mut Panel| p.open = Some(sheet);
    type Change = Box<dyn Fn(&mut Status, &mut Settings, &mut Panel)>;
    let all: Vec<(&str, Vec<Event>, Change)> = vec![
        (
            "live",
            vec![],
            Box::new(|_, s, _| s.tested = Some((56.0, "SM-A217F 1280x720@30".into()))),
        ),
        (
            "over",
            vec![],
            Box::new(move |s, _, p| {
                s.speed = Some(speed([72.0, 4.6, 0.8, 3.3], true));
                p.open = Some(Sheet::Delay);
            }),
        ),
        (
            "delay",
            vec![],
            Box::new(move |s, _, p| {
                s.speed = Some(speed([34.0, 2.2, 3.1, 8.4], false));
                p.open = Some(Sheet::Delay);
            }),
        ),
        (
            "frame",
            vec![],
            Box::new(|_, s, p| {
                s.view.crop = [10, 0, 0, 12];
                p.open = Some(Sheet::Frame);
            }),
        ),
        ("image", vec![], Box::new(sheet(Sheet::Image))),
        ("quality", vec![], Box::new(sheet(Sheet::Quality))),
        (
            "list",
            click((800.0, 170.0)),
            Box::new(sheet(Sheet::Quality)),
        ),
        ("outputs", vec![], Box::new(sheet(Sheet::Outputs))),
        (
            "settings",
            vec![],
            Box::new(move |s, c, p| {
                s.cable = Some(cable(false));
                c.address = "192.168.1".into();
                p.open = Some(Sheet::Link);
            }),
        ),
        ("looking", vec![], Box::new(|s, _, _| gone(s))),
        (
            "lost",
            vec![],
            Box::new(|s, _, _| {
                gone(s);
                s.lost = Lost::Camera;
            }),
        ),
        (
            "network",
            vec![],
            Box::new(|s, _, _| {
                gone(s);
                s.problem = Some((About::Network, "example".into()));
            }),
        ),
        ("starting", vec![], Box::new(|s, _, _| s.speed = None)),
        ("off", vec![], Box::new(|_, c, _| c.preview = false)),
        (
            "pair",
            vec![],
            Box::new(|s, _, p| {
                gone(s);
                p.pairing = true;
            }),
        ),
        (
            "forget",
            vec![],
            Box::new(|_, _, p| p.ask = Some(Ask::ForgetAll)),
        ),
        (
            "remove",
            vec![],
            Box::new(|_, _, p| {
                let key = p.engine.phones.lock().unwrap().list[1].key;
                p.ask = Some(Ask::Forget(key));
            }),
        ),
        (
            "phones",
            vec![],
            Box::new(|s, _, p| {
                s.who = Some(p.engine.phones.lock().unwrap().list[0].key);
                p.open = Some(Sheet::Phones);
            }),
        ),
        (
            "link",
            vec![],
            Box::new(|s, _, p| {
                s.info.plugged = true;
                p.open = Some(Sheet::Link);
            }),
        ),
        ("plugged", vec![], Box::new(|s, _, _| s.info.plugged = true)),
        ("moving", vec![], Box::new(|s, _, _| s.moving = true)),
        (
            "bycable",
            vec![],
            Box::new(|s, _, p| {
                gone(s);
                s.plugged = true;
                (p.pairing, p.by_cable) = (true, true);
            }),
        ),
        (
            "meets",
            vec![],
            Box::new(|s, _, _| {
                gone(s);
                s.meets = Some("Galaxy A21s".into());
            }),
        ),
        (
            "onlycable",
            vec![],
            Box::new(|s, c, _| {
                gone(s);
                c.link = Link::Cable;
            }),
        ),
        (
            "internet",
            vec![],
            Box::new(move |s, _, _| s.cable = Some(cable(true))),
        ),
        (
            "testing",
            vec![],
            Box::new(|s, _, _| {
                s.test = Test::Running(Instant::now() - Duration::from_secs(7));
            }),
        ),
        (
            "stack",
            vec![],
            Box::new(move |s, _, _| {
                s.cable = Some(cable(true));
                s.webcam = Webcam::Failed("example".into());
                s.info.error = "The camera refused 1920x1080@60.".into();
            }),
        ),
        (
            "opened",
            vec![Event::PointerMoved(Pos2::new(800.0, 500.0))],
            Box::new(move |s, _, _| {
                s.cable = Some(cable(true));
                s.webcam = Webcam::Failed("example".into());
                s.info.error = "The camera refused 1920x1080@60.".into();
            }),
        ),
    ];
    for (name, events, change) in &all {
        for dark in [true, false] {
            shot(&folder, name, (980, 624), dark, 1.2, events, change)?;
        }
    }
    let (name, events, change) = &all[3];
    shot(
        &folder,
        &format!("{name}-small"),
        (840, 480),
        true,
        1.2,
        events,
        change,
    )
}
