//! The app's window. It draws only when something changed, and nothing while minimised.

use crate::Res;
use crate::engine::{Engine, News, Running, Status, Test};
use crate::gpu::create_device;
use crate::settings::{ASPECTS, MAX_CROP, Settings, View, load_key, pairing_text, replace_key};
use crate::share::{NAME, Share, TEXTURES};
use crate::webcam::shared_view;
use egui::{Align, Color32, ComboBox, Layout, RichText, Slider, Ui, Vec2, vec2};
use egui_winit::accesskit_winit;
use std::sync::Arc;
use std::sync::atomic::Ordering::*;
use std::time::Instant;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::Interface;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalSize};
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::platform::windows::WindowAttributesExtWindows;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::{Icon, Window, WindowId};

pub const TITLE: &str = "PhoneCam";
pub const CLASS: &str = "PhoneCam.Window";
const GOOD: Color32 = Color32::from_rgb(46, 160, 67);
const WAITING: Color32 = Color32::from_rgb(210, 140, 20);

pub enum Message {
    News(News),
    Access(accesskit_winit::Event),
}

impl From<accesskit_winit::Event> for Message {
    fn from(event: accesskit_winit::Event) -> Self {
        Message::Access(event)
    }
}

/// Shows the window and runs everything until it is closed.
pub fn run() -> Res<()> {
    let events = EventLoop::<Message>::with_user_event().build()?;
    let (key, new) = load_key()?;
    let settings = Settings::load();
    let proxy = events.create_proxy();
    let tell = proxy.clone();
    let running = Engine::start(Share::open(NAME)?, settings.clone(), key, move |news| {
        let _ = tell.send_event(Message::News(news)); // fails only while closing
    });
    let mut app = App {
        proxy,
        panel: Panel {
            engine: running.engine.clone(),
            pairing: new,
            connected: false,
            sure: false,
            code: qr_code(&pairing_text(&key))?,
        },
        saved: settings,
        shown: None,
        failure: None,
        _running: running,
    };
    events.run_app(&mut app)?;
    app.save();
    app.failure.map_or(Ok(()), Err)
}

struct App {
    proxy: EventLoopProxy<Message>,
    panel: Panel,
    /// The settings as they are on disk.
    saved: Settings,
    shown: Option<Shown>,
    failure: Option<Box<dyn std::error::Error>>,
    _running: Running,
}

struct Shown {
    // Before the window, which it draws into.
    screen: Screen,
    winit: egui_winit::State,
    window: Window,
}

impl App {
    fn save(&mut self) {
        let now = self.panel.engine.settings.lock().unwrap().clone();
        if now != self.saved {
            if let Err(e) = now.save() {
                let text = format!("Can't save the settings: {e}");
                self.panel
                    .engine
                    .change(|status| status.problem = Some(text));
            }
            self.saved = now;
        }
    }

    fn open(&self, events: &ActiveEventLoop) -> Res<Shown> {
        let attributes = Window::default_attributes()
            .with_title(TITLE)
            .with_class_name(CLASS)
            .with_inner_size(LogicalSize::new(980.0, 640.0))
            .with_min_inner_size(LogicalSize::new(640.0, 420.0))
            .with_window_icon(icon())
            .with_visible(false); // the screen reader link must exist before it shows
        let window = events.create_window(attributes)?;
        let ctx = egui::Context::default();
        style(&ctx);
        let id = ctx.viewport_id();
        let scale = Some(window.scale_factor() as f32);
        let mut winit = egui_winit::State::new(ctx, id, &window, scale, window.theme(), None);
        winit.init_accesskit(events, &window, self.proxy.clone());
        let screen = Screen::new(&window)?;
        window.set_visible(true);
        Ok(Shown {
            screen,
            winit,
            window,
        })
    }

    fn draw(&mut self, events: &ActiveEventLoop) -> Res<()> {
        let Some(shown) = &mut self.shown else {
            return Ok(());
        };
        let size = shown.window.inner_size();
        if size.width == 0 || size.height == 0 || shown.window.is_minimized() == Some(true) {
            return Ok(());
        }
        let engine = self.panel.engine.clone();
        let preview = engine.settings.lock().unwrap().preview;
        let picture = shown.screen.picture(&engine.share, preview);
        let input = shown.winit.take_egui_input(&shown.window);
        let ctx = shown.winit.egui_ctx().clone();
        let output = ctx.run_ui(input, |ui| self.panel.show(ui, picture));
        let (shapes, platform, views) = egui_directx11::split_output(output);
        shown.winit.handle_platform_output(&shown.window, platform);
        shown.screen.draw(&ctx, shapes, size)?;
        // egui asks for another round while something moves, such as a blinking cursor.
        let again = views.values().map(|v| v.repaint_delay).min();
        events.set_control_flow(match again.and_then(|d| Instant::now().checked_add(d)) {
            Some(at) if again.unwrap().as_secs() < 3600 => ControlFlow::WaitUntil(at),
            _ => ControlFlow::Wait,
        });
        self.save();
        Ok(())
    }

    fn redraw(&self) {
        if let Some(shown) = &self.shown {
            shown.window.request_redraw();
        }
    }
}

impl ApplicationHandler<Message> for App {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        match self.open(events) {
            Ok(shown) => self.shown = Some(shown),
            Err(e) => {
                self.failure = Some(e);
                events.exit();
            }
        }
    }

    fn new_events(&mut self, _: &ActiveEventLoop, cause: winit::event::StartCause) {
        if matches!(cause, winit::event::StartCause::ResumeTimeReached { .. }) {
            self.redraw();
        }
    }

    fn user_event(&mut self, _: &ActiveEventLoop, message: Message) {
        match message {
            Message::News(News::Picture) => {
                if self.panel.engine.settings.lock().unwrap().preview {
                    self.redraw();
                }
            }
            Message::News(News::Status) => self.redraw(),
            Message::Access(event) => {
                use accesskit_winit::WindowEvent::*;
                if let Some(shown) = &mut self.shown {
                    let ctx = shown.winit.egui_ctx();
                    match event.window_event {
                        InitialTreeRequested => ctx.enable_accesskit(),
                        ActionRequested(action) => shown.winit.on_accesskit_action_request(action),
                        AccessibilityDeactivated => ctx.disable_accesskit(),
                    }
                }
                self.redraw();
            }
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(shown) = &mut self.shown else {
            return;
        };
        if matches!(event, WindowEvent::RedrawRequested) {
            if let Err(e) = self.draw(events) {
                self.failure = Some(e);
                events.exit();
            }
            return;
        }
        if shown.winit.on_window_event(&shown.window, &event).repaint {
            shown.window.request_redraw();
        }
        if matches!(event, WindowEvent::CloseRequested) {
            events.exit();
        }
    }
}

/// The window's Direct3D side.
struct Screen {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    chain: IDXGISwapChain1,
    size: PhysicalSize<u32>,
    renderer: egui_directx11::Renderer,
    /// The shared pictures, for this change of `share.textures`.
    pictures: Option<(i64, Vec<egui::TextureId>)>,
}

const FORMAT: DXGI_FORMAT = DXGI_FORMAT_R8G8B8A8_UNORM;

impl Screen {
    fn new(window: &Window) -> Res<Self> {
        let RawWindowHandle::Win32(handle) = window.window_handle()?.as_raw() else {
            return Err("no window handle".into());
        };
        // ponytail: the main graphics card. With two cards and OBS on the other one there is no
        // preview; it would need a copy between cards.
        let (device, context, _) = create_device(0)?;
        let size = window.inner_size();
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: size.width,
            Height: size.height,
            Format: FORMAT,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            ..Default::default()
        };
        let hwnd = HWND(handle.hwnd.get() as *mut _);
        let chain = unsafe {
            let factory: IDXGIFactory2 = device.cast::<IDXGIDevice>()?.GetAdapter()?.GetParent()?;
            let chain = factory.CreateSwapChainForHwnd(&device, hwnd, &desc, None, None)?;
            factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER)?;
            chain
        };
        Ok(Self {
            renderer: egui_directx11::Renderer::new(&device)?,
            device,
            context,
            chain,
            size,
            pictures: None,
        })
    }

    /// The newest picture and its size.
    fn picture(&mut self, share: &Share, wanted: bool) -> Option<(egui::TextureId, Vec2)> {
        let id = share.latest.load(Acquire);
        let change = if wanted { id >> 32 } else { 0 };
        if self.pictures.as_ref().map_or(0, |p| p.0) != change {
            for old in self.pictures.take().into_iter().flat_map(|p| p.1) {
                self.renderer.unregister_user_texture(old);
            }
            if change != 0 {
                let opened: Res<Vec<_>> = share.textures.iter().map(|h| self.open(h)).collect();
                let views = opened.unwrap_or_default(); // empty: tried once, no preview
                let ids = views
                    .into_iter()
                    .map(|v| self.renderer.register_user_texture(v))
                    .collect();
                self.pictures = Some((change, ids));
            }
        }
        let texture = self
            .pictures
            .as_ref()?
            .1
            .get(id as u32 as usize % TEXTURES)?;
        let size = vec2(
            share.width.load(Relaxed) as f32,
            share.height.load(Relaxed) as f32,
        );
        Some((*texture, size))
    }

    fn open(&self, handle: &std::sync::atomic::AtomicU32) -> Res<ID3D11ShaderResourceView> {
        let mut texture: Option<ID3D11Texture2D> = None;
        let handle = HANDLE(handle.load(Relaxed) as usize as *mut _);
        unsafe { self.device.OpenSharedResource(handle, &mut texture)? };
        shared_view(&self.device, &texture.ok_or("no shared texture")?)
    }

    fn draw(
        &mut self,
        ctx: &egui::Context,
        shapes: egui_directx11::RendererOutput,
        size: PhysicalSize<u32>,
    ) -> Res<()> {
        unsafe {
            if size != self.size {
                self.context.OMSetRenderTargets(None, None);
                self.chain.ResizeBuffers(
                    0,
                    size.width,
                    size.height,
                    DXGI_FORMAT_UNKNOWN,
                    DXGI_SWAP_CHAIN_FLAG(0),
                )?;
                self.size = size;
            }
            let buffer: ID3D11Texture2D = self.chain.GetBuffer(0)?;
            let mut target = None;
            self.device
                .CreateRenderTargetView(&buffer, None, Some(&mut target))?;
            let target = target.ok_or("no render target")?;
            self.context.ClearRenderTargetView(&target, &[0.0; 4]);
            self.renderer.render(&self.context, &target, ctx, shapes)?;
            self.context.OMSetRenderTargets(None, None);
            self.chain.Present(1, DXGI_PRESENT(0)).ok()?;
        }
        Ok(())
    }
}

/// Everything inside the window.
struct Panel {
    engine: Arc<Engine>,
    pairing: bool,
    /// As of the last drawing.
    connected: bool,
    /// Asked once more before phones are forgotten.
    sure: bool,
    code: qrcode::QrCode,
}

impl Panel {
    fn show(&mut self, ui: &mut Ui, picture: Option<(egui::TextureId, Vec2)>) {
        let status = self.engine.status.lock().unwrap().clone();
        let before = self.engine.settings.lock().unwrap().clone();
        let mut settings = before.clone();
        if status.phone.is_some() && !self.connected {
            self.pairing = false; // the code has done its work
        }
        self.connected = status.phone.is_some();
        egui::Panel::right("controls")
            .exact_size(330.0)
            .resizable(false)
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.add_space(6.0);
                    camera(ui, &status, &mut settings);
                    picture_controls(ui, &mut settings.view);
                    self.usage(ui, &status, &mut settings);
                });
            });
        egui::CentralPanel::default().show(ui, |ui| {
            self.header(ui, &status, &settings);
            ui.add_space(8.0);
            if self.pairing {
                self.pairing(ui);
            } else if status.phone.is_none() {
                looking(ui);
            } else if let Some((texture, size)) = picture {
                let scale = (ui.available_size() / size).min_elem().max(0.0);
                ui.centered_and_justified(|ui| {
                    ui.add(
                        egui::Image::new((texture, size * scale)).alt_text("The phone's picture"),
                    );
                });
            } else if settings.preview {
                ui.label("Waiting for the first picture…");
            } else {
                ui.label("The preview is off. OBS and the webcam still get the picture.");
            }
        });
        if settings != before {
            // Only what was changed here: a delay test may have ended meanwhile.
            settings.tested = self.engine.settings.lock().unwrap().tested.clone();
            *self.engine.settings.lock().unwrap() = settings;
        }
    }

    fn header(&self, ui: &mut Ui, status: &Status, settings: &Settings) {
        ui.horizontal(|ui| {
            let (colour, text) = match status.phone {
                Some(_) => {
                    let by = if status.cable.is_some() {
                        "by cable"
                    } else {
                        "over Wi-Fi"
                    };
                    (GOOD, format!("Connected to {} {by}", status.info.name))
                }
                None => (WAITING, "Looking for your phone".into()),
            };
            let (dot, _) = ui.allocate_exact_size(vec2(12.0, 12.0), egui::Sense::hover());
            ui.painter().circle_filled(dot.center(), 5.0, colour);
            ui.label(RichText::new(text).size(18.0).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                badge(ui, status, settings);
            });
        });
        for problem in [&status.problem, &Some(status.info.error.clone())] {
            if let Some(text) = problem.as_ref().filter(|t| !t.is_empty()) {
                ui.colored_label(ui.visuals().error_fg_color, text);
            }
        }
        if let Some(cable) = status.cable.filter(|c| c.internet) {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    WAITING,
                    "Windows can use this phone's internet over the cable.",
                );
                if ui
                    .button("Block it…")
                    .on_hover_text(
                        "The video never uses the internet, but Windows might send other traffic \
                         through the phone. Windows asks for permission once per phone.",
                    )
                    .clicked()
                {
                    self.engine.allow_internet(cable, false);
                }
            });
        }
        let Some(speed) = &status.speed else {
            return;
        };
        let ms = |v: Option<f64>| v.map_or("–".into(), |v| format!("{v:.0}"));
        let fine = |v: Option<f64>| v.map_or("–".into(), |v| format!("{v:.1}"));
        ui.horizontal(|ui| match speed.total {
            Some(total) => {
                ui.label(RichText::new(format!("{total:.0} ms")).size(30.0).strong());
                ui.label(format!(
                    "from the camera to OBS\n95% of frames: {} ms or less",
                    ms(speed.total_p95)
                ));
            }
            None => {
                let known = [speed.phone, speed.link, speed.pc]
                    .into_iter()
                    .flatten()
                    .sum::<f64>();
                ui.label(RichText::new(format!("{known:.0} ms")).size(30.0).strong());
                ui.label("from the camera to this PC\nAdd PhoneCam Live in OBS to see the rest");
            }
        })
        .response
        .on_hover_text(
            "This trusts the phone's own clock, which can miss part of the delay. \
             \"Test real delay\" films the screen and misses nothing.",
        );
        ui.label(format!(
            "Phone {} + network {} + PC {} + OBS {} ms   |   {:.0} fps, {:.1} Mbit/s, {} dropped",
            ms(speed.phone),
            fine(speed.link),
            fine(speed.pc),
            fine(speed.obs),
            speed.fps,
            speed.mbps,
            speed.dropped + speed.held,
        ));
    }

    fn pairing(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            draw_code(ui, &self.code);
            ui.vertical(|ui| {
                ui.heading("Pair your phone");
                ui.label("1. Open PhoneCam on the phone.\n2. Tap Pair.\n3. Point it at this code.");
                ui.add_space(8.0);
                ui.label("Keep the code private: it lets a device receive the phone's camera.");
                ui.add_space(8.0);
                if !self.sure {
                    if ui.button("Forget paired phones…").clicked() {
                        self.sure = true;
                    }
                } else {
                    ui.label("Every paired phone has to scan a new code. Continue?");
                    ui.horizontal(|ui| {
                        if ui.button("Forget them").clicked() {
                            self.sure = false;
                            self.forget();
                        }
                        if ui.button("Keep them").clicked() {
                            self.sure = false;
                        }
                    });
                }
                if ui.button("Close").clicked() {
                    (self.pairing, self.sure) = (false, false);
                }
            });
        });
    }

    fn forget(&mut self) {
        let done = replace_key().and_then(|key| {
            self.code = qr_code(&pairing_text(&key))?;
            self.engine.use_key(key);
            Ok(())
        });
        if let Err(e) = done {
            // Not `change`: this runs while drawing, and the next frame shows it anyway.
            let text = format!("Can't make a new code: {e}");
            self.engine.status.lock().unwrap().problem = Some(text);
        }
    }

    fn usage(&mut self, ui: &mut Ui, status: &Status, s: &mut Settings) {
        section(ui, "This PC");
        ui.checkbox(&mut s.preview, "Show the preview");
        ui.checkbox(&mut s.webcam, "Webcam for Zoom, Teams and browsers");
        if s.webcam && !status.webcam.is_empty() {
            ui.small(&status.webcam);
        }
        let testing = status.test == Test::Running;
        let ready = status.speed.as_ref().is_some_and(|v| v.obs.is_some());
        ui.add_enabled_ui(!testing && ready, |ui| {
            let button = ui.button("Test real delay").on_disabled_hover_text(
                "Connect the phone and add PhoneCam Live to a visible scene in OBS first.",
            );
            if button.clicked() {
                self.engine.test_delay();
            }
        });
        match &status.test {
            Test::None => {
                ui.small("Fills the screen with a pattern for 20 seconds. Point the phone at it.");
            }
            Test::Running => {
                ui.small("Point the phone at the pattern. Esc stops.");
            }
            Test::Done(Ok((p50, p95))) => {
                ui.small(format!(
                    "Real life to OBS: {p50:.0} ms, 95% of frames {p95:.0} ms or less."
                ));
            }
            Test::Done(Err(why)) => {
                ui.small(format!("No result: {why}."));
            }
        }
        ui.add_space(4.0);
        if ui.button("Pair a phone…").clicked() {
            self.pairing = true;
        }
        if let Some(cable) = status.cable.filter(|c| !c.internet) {
            ui.small("The cable carries only video: Windows can't use this phone's internet.");
            if ui.button("Allow its internet again…").clicked() {
                self.engine.allow_internet(cable, true);
            }
        }
        let label = ui.label("Phone address, if it isn't found by itself");
        ui.add(
            egui::TextEdit::singleline(&mut s.address)
                .hint_text("for example 192.168.1.20")
                .char_limit(45),
        )
        .labelled_by(label.id);
        let typed = s.address.trim();
        if !typed.is_empty() && typed.parse::<std::net::IpAddr>().is_err() {
            ui.small("Not a complete address yet, so PhoneCam searches everywhere.");
        }
        ui.add_space(8.0);
    }
}

/// Promises only what the filmed test showed for this phone in this mode.
fn badge(ui: &mut Ui, status: &Status, settings: &Settings) {
    let Some((p95, what)) = &settings.tested else {
        return;
    };
    if status.phone.is_none() || *what != status.info.tested_as() {
        return;
    }
    let (text, colour) = if *p95 <= 60.0 {
        ("60 ms verified".to_string(), GOOD)
    } else {
        (format!("Tested: {p95:.0} ms"), WAITING)
    };
    egui::Frame::new()
        .fill(colour)
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(text).color(Color32::BLACK).strong())
        })
        .response
        .on_hover_text("Filmed from the screen: 95% of frames took this long or less.");
}

fn section(ui: &mut Ui, name: &str) {
    ui.add_space(6.0);
    ui.label(RichText::new(name).size(16.0).strong());
    ui.separator();
}

/// One line of an open list. True if chosen, by any means: egui closes the list only for a mouse.
fn choice(ui: &mut Ui, current: bool, text: &str) -> bool {
    let chosen = ui.selectable_label(current, text).clicked();
    if chosen {
        ui.close();
    }
    chosen
}

fn camera(ui: &mut Ui, status: &Status, s: &mut Settings) {
    section(ui, "Camera");
    let Some(camera) = status.info.camera(&s.camera).cloned() else {
        ui.label("Connect the phone to change its camera.");
        return;
    };
    let before = (s.camera.clone(), s.size.clone(), s.hevc);
    ComboBox::from_label("Camera")
        .selected_text(&camera.name)
        .show_ui(ui, |ui| {
            for c in &status.info.cameras {
                let used = c.id == camera.id;
                if choice(ui, used, &c.name) && !used {
                    s.camera = c.id.clone();
                }
            }
        });
    let readable = |mode: &str| match mode.split_once('@') {
        Some((size, fps)) => format!(
            "{}p, {fps} fps",
            size.split('x').next_back().unwrap_or(size)
        ),
        None => "Fastest (recommended)".into(),
    };
    let known = camera.modes.contains(&s.size);
    let current = if known { s.size.clone() } else { "auto".into() };
    ComboBox::from_label("Resolution")
        .selected_text(readable(&current))
        .show_ui(ui, |ui| {
            for mode in std::iter::once("auto").chain(camera.modes.iter().map(String::as_str)) {
                if choice(ui, mode == current, &readable(mode)) {
                    s.size = mode.into();
                }
            }
        });
    ui.add(
        Slider::new(&mut s.mbps, 2..=40)
            .logarithmic(true)
            .suffix(" Mbit/s")
            .text("Quality"),
    );
    if status.info.hevc {
        ui.checkbox(
            &mut s.hevc,
            "HEVC: sharper at the same Mbit/s, may be slower",
        );
    }
    if (s.camera.clone(), s.size.clone(), s.hevc) != before {
        s.forget_moment(); // a camera that starts again would hold unfinished settings
        if s.camera != before.0 {
            (s.zoom, s.brightness) = (1.0, 0);
        }
    }
    if camera.zoom.0 < camera.zoom.1 {
        let range = camera.zoom.0..=camera.zoom.1;
        ui.add(
            Slider::new(&mut s.zoom, range)
                .logarithmic(true)
                .fixed_decimals(1)
                .suffix("x")
                .text("Zoom"),
        );
        ui.small("Zooming in to 2x or more can lower the delay. Move the phone back to fit.");
    }
    if camera.brightness.0 < camera.brightness.1 {
        let range = camera.brightness.0..=camera.brightness.1;
        ui.add(Slider::new(&mut s.brightness, range).text("Brightness"));
    }
    ui.checkbox(&mut s.lock_focus, "Hold the focus");
    ui.checkbox(&mut s.lock_exposure, "Hold brightness and colour");
    if camera.torch {
        ui.checkbox(&mut s.torch, "Light");
    }
}

fn picture_controls(ui: &mut Ui, view: &mut View) {
    section(ui, "Picture");
    ui.horizontal(|ui| {
        if ui.button("Turn left").clicked() {
            view.turns = (view.turns + 3) % 4;
        }
        if ui.button("Turn right").clicked() {
            view.turns = (view.turns + 1) % 4;
        }
        ui.checkbox(&mut view.mirror, "Mirror");
    });
    let readable = |shape: Option<(u8, u8)>| match ASPECTS.iter().find(|a| Some(a.0) == shape) {
        Some(((w, h), used_for)) => format!("{w}:{h} ({used_for})"),
        None => "Original".into(),
    };
    ComboBox::from_label("Aspect ratio")
        .width(200.0)
        .height(300.0) // all of them, without scrolling
        .selected_text(readable(view.aspect))
        .show_ui(ui, |ui| {
            for shape in std::iter::once(None).chain(ASPECTS.iter().map(|a| Some(a.0))) {
                if choice(ui, shape == view.aspect, &readable(shape)) {
                    view.aspect = shape;
                }
            }
        });
    if view.turns.is_multiple_of(2) && view.aspect.is_some_and(|(w, h)| w < h) {
        ui.small("Sharper: hold the phone upright, then press Turn left or Turn right.");
    }
    ui.collapsing("Crop", |ui| {
        for (side, cut) in ["Left", "Right", "Top", "Bottom"]
            .iter()
            .zip(&mut view.crop)
        {
            ui.add(Slider::new(cut, 0..=MAX_CROP).suffix("%").text(*side));
        }
        if view.aspect.is_some() {
            ui.small(
                "The aspect ratio is cut from the middle of what is left, so this also moves it.",
            );
        }
        if ui.button("Undo crop").clicked() {
            view.crop = [0; 4];
        }
    });
}

fn looking(ui: &mut Ui) {
    ui.label("Open PhoneCam on your phone and keep it open. It connects by itself.");
    ui.add_space(4.0);
    ui.label(
        "Wi-Fi: the phone and this PC must be on the same network.\n\
         Cable: turn on USB tethering on the phone, and turn off mobile data, \
         or Windows may use it.\n\
         New phone: choose Pair a phone on the right.",
    );
}

fn qr_code(text: &str) -> Res<qrcode::QrCode> {
    Ok(qrcode::QrCode::new(text).map_err(|e| e.to_string())?)
}

fn draw_code(ui: &mut Ui, code: &qrcode::QrCode) {
    const QUIET: usize = 4; // the white edge that scanners need
    let across = code.width() + 2 * QUIET;
    // Whole pixels per square keep the edges sharp.
    let pixel = 1.0 / ui.ctx().pixels_per_point();
    let square = (300.0 / across as f32 / pixel).floor().max(2.0) * pixel;
    let (area, response) =
        ui.allocate_exact_size(Vec2::splat(square * across as f32), egui::Sense::hover());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Image, true, "Pairing code for the phone")
    });
    ui.painter().rect_filled(area, 0, Color32::WHITE);
    for (i, colour) in code.to_colors().into_iter().enumerate() {
        if colour == qrcode::Color::Dark {
            let at = vec2(
                (i % code.width() + QUIET) as f32,
                (i / code.width() + QUIET) as f32,
            );
            let place = egui::Rect::from_min_size(area.min + at * square, Vec2::splat(square));
            ui.painter().rect_filled(place, 0, Color32::BLACK);
        }
    }
}

fn style(ctx: &egui::Context) {
    // Windows' own font, with egui's as the fallback.
    if let Ok(font) = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
        let mut fonts = egui::FontDefinitions::default();
        let data = egui::FontData::from_owned(font);
        fonts.font_data.insert("segoe".into(), Arc::new(data));
        let family = fonts.families.get_mut(&egui::FontFamily::Proportional);
        family.unwrap().insert(0, "segoe".into());
        ctx.set_fonts(fonts);
    }
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = vec2(8.0, 8.0);
        style.spacing.button_padding = vec2(10.0, 5.0);
        style.spacing.slider_width = 150.0;
        for font in style.text_styles.values_mut() {
            font.size *= 1.1;
        }
    });
}

fn icon() -> Option<Icon> {
    Icon::from_rgba(include_bytes!("../icon.rgba").to_vec(), 32, 32).ok()
}
