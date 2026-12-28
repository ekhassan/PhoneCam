//! The app's window. It draws only when something changed, and nothing while minimised.

use crate::Res;
use crate::engine::{About, Engine, News, Running};
use crate::gpu::create_device;
use crate::look;
use crate::phones::Phones;
use crate::settings::Settings;
use crate::share::{NAME, Share, TEXTURES};
use crate::view::{Panel, Pictures};
use crate::webcam::shared_view;
use egui::{Vec2, vec2};
use egui_winit::accesskit_winit;
use std::sync::atomic::Ordering::*;
use std::time::Instant;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Interface;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalSize};
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::platform::windows::{Color, WindowAttributesExtWindows, WindowExtWindows};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::{Icon, Window, WindowId};

pub const TITLE: &str = "PhoneCam";
pub const CLASS: &str = "PhoneCam.Window";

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
    let phones = Phones::load()?;
    let new = phones.list.is_empty();
    let settings = Settings::load();
    let proxy = events.create_proxy();
    let tell = proxy.clone();
    let running = Engine::start(Share::open(NAME)?, settings.clone(), phones, move |news| {
        let _ = tell.send_event(Message::News(news)); // fails only while closing
    })?;
    let mut app = App {
        proxy,
        panel: Panel::new(running.engine.clone(), new, still())?,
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
    /// The title and the theme it has now.
    title: (String, Option<bool>),
}

impl App {
    fn save(&mut self) {
        let now = self.panel.engine.settings.lock().unwrap().clone();
        if now != self.saved {
            if let Err(e) = now.save() {
                let problem = (About::Settings, e.to_string());
                self.panel
                    .engine
                    .change(|status| status.problem = Some(problem));
            }
            self.saved = now;
        }
    }

    fn open(&self, events: &ActiveEventLoop) -> Res<Shown> {
        let attributes = Window::default_attributes()
            .with_title(TITLE)
            .with_class_name(CLASS)
            .with_inner_size(LogicalSize::new(980.0, 624.0))
            .with_min_inner_size(LogicalSize::new(840.0, 480.0))
            .with_window_icon(icon())
            .with_visible(false); // the screen reader link must exist before it shows
        let window = events.create_window(attributes)?;
        let ctx = egui::Context::default();
        look::apply(&ctx, self.panel.toasts.still);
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
            title: Default::default(),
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
        let (preview, theme) = {
            let s = engine.settings.lock().unwrap();
            (s.preview, s.theme)
        };
        let pictures = Pictures {
            cut: shown.screen.picture(0, &engine.share, preview),
            whole: shown.screen.picture(1, &engine.whole, preview),
        };
        let input = shown.winit.take_egui_input(&shown.window);
        let ctx = shown.winit.egui_ctx().clone();
        ctx.set_theme(theme);
        let output = ctx.run_ui(input, |ui| self.panel.show(ui, pictures));
        let (shapes, platform, views) = egui_directx11::split_output(output);
        shown.winit.handle_platform_output(&shown.window, platform);
        let title = (
            self.panel.title(),
            Some(ctx.global_style().visuals.dark_mode),
        );
        if title != shown.title {
            shown.window.set_title(&title.0);
            let l = look::of(title.1 == Some(true));
            let colour = |c: egui::Color32| Color::from_rgb(c.r(), c.g(), c.b());
            // Windows 10 keeps its own colours.
            shown
                .window
                .set_title_background_color(Some(colour(l.surface)));
            shown.window.set_title_text_color(colour(l.text));
            shown.title = title;
        }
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
            Message::News(News::Status) => {
                self.save(); // a minimised window never redraws
                self.redraw();
            }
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
        match event {
            WindowEvent::CloseRequested => events.exit(),
            WindowEvent::Resized(size) if size.width == 0 => {
                self.panel.toasts.pause();
                events.set_control_flow(ControlFlow::Wait);
            }
            _ => {}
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
    /// The shared pictures, cut and whole, for this change of `share.textures`.
    pictures: [Option<(i64, Vec<egui::TextureId>)>; 2],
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
            pictures: [None, None],
        })
    }

    /// The newest picture and its size.
    fn picture(
        &mut self,
        kind: usize,
        share: &Share,
        wanted: bool,
    ) -> Option<(egui::TextureId, Vec2)> {
        let id = share.latest.load(Acquire);
        let change = if wanted { id >> 32 } else { 0 };
        if self.pictures[kind].as_ref().map_or(0, |p| p.0) != change {
            for old in self.pictures[kind].take().into_iter().flat_map(|p| p.1) {
                self.renderer.unregister_user_texture(old);
            }
            if change != 0 {
                let opened: Res<Vec<_>> = share.textures.iter().map(|h| self.open(h)).collect();
                let views = opened.unwrap_or_default(); // empty: tried once, no preview
                let ids = views
                    .into_iter()
                    .map(|v| self.renderer.register_user_texture(v))
                    .collect();
                self.pictures[kind] = Some((change, ids));
            }
        }
        let texture = self.pictures[kind]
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

/// True if Windows is set to show no animations.
fn still() -> bool {
    let mut moves = windows::core::BOOL(1);
    let to = Some((&raw mut moves).cast());
    let flags = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0);
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, to, flags);
    }
    !moves.as_bool()
}

fn icon() -> Option<Icon> {
    Icon::from_rgba(include_bytes!("../icon.rgba").to_vec(), 32, 32).ok()
}
