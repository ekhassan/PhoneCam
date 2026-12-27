//! Everything behind the window: finds the phone, decodes its video, shares it with OBS and the
//! webcam, and keeps a status for the window to show.

use crate::control::{self, Control};
use crate::gpu::Gpu;
use crate::settings::{PhoneInfo, Settings};
use crate::share::{Share, Times};
use crate::stats::{percentile, qpc, qpc_per_ms};
use crate::{Res, delay, net, webcam};
use phonecam_core::crypto::Key;
use phonecam_core::pc::{self, Event, Next};
use phonecam_core::phone::CABLE;
use phonecam_core::{PORT, now_us};
use std::cell::Cell;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::thread::{JoinHandle, Thread};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Status {
    /// The phone's address while it is connected.
    pub phone: Option<IpAddr>,
    /// Set while the phone is connected by cable.
    pub cable: Option<net::Cable>,
    pub info: PhoneInfo,
    pub speed: Option<Speed>,
    /// Why there is no phone any more.
    pub lost: Lost,
    /// Something the user should know, and what the computer said about it. Cleared by the next
    /// connection, or when it is over.
    pub problem: Option<(About, String)>,
    pub webcam: Webcam,
    pub test: Test,
    /// Windows is asking about the cable's internet.
    pub asking: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum About {
    Network,
    Video,
    Webcam,
    Settings,
    Code,
    Internet,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Lost {
    #[default]
    No,
    Phone,
    /// The phone said that its camera stopped, then hung up.
    Camera,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub enum Webcam {
    #[default]
    Off,
    Starting,
    On,
    Failed(String),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub enum Test {
    #[default]
    None,
    Running(Instant),
    /// The median and the 95th percentile in ms, or why there is no result.
    Done(Result<(f64, f64), String>),
}

/// The last second of video. Delays are medians in ms, by the phone's own timestamps.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Speed {
    pub fps: f64,
    pub mbps: f64,
    pub phone: Option<f64>,
    pub link: Option<f64>,
    pub pc: Option<f64>,
    /// Waiting for OBS to draw it. None while no OBS source is visible.
    pub obs: Option<f64>,
    pub total: Option<f64>,
    pub total_p95: Option<f64>,
    pub dropped: u64,
    /// Frames the decoder kept back.
    pub held: u64,
}

/// What just changed, for the window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum News {
    Status,
    Picture,
}

pub struct Engine {
    pub settings: Mutex<Settings>,
    pub status: Mutex<Status>,
    pub share: Share,
    /// The picture without its cut, for changing the cut. Only made while `want_whole` is set.
    pub whole: Share,
    pub want_whole: AtomicBool,
    pub retry_webcam: AtomicBool,
    pub stop_test: AtomicBool,
    pub(crate) stop: AtomicBool,
    key: Mutex<Key>,
    new_key: AtomicBool,
    /// The decoder lost its place and needs a keyframe.
    broken: AtomicBool,
    tell: Box<dyn Fn(News) + Send + Sync>,
}

/// Stops the engine when dropped.
pub struct Running {
    pub engine: Arc<Engine>,
    threads: Vec<JoinHandle<()>>,
}

impl Engine {
    pub fn start(
        share: Share,
        settings: Settings,
        key: Key,
        tell: impl Fn(News) + Send + Sync + 'static,
    ) -> Res<Running> {
        let engine = Arc::new(Self::idle(share, settings, key, tell)?);
        net::watch();
        let (tx, rx) = channel();
        let e = engine.clone();
        let webcam = std::thread::spawn(move || webcam::run(&e, &e.share));
        let watcher = webcam.thread().clone();
        let e = engine.clone();
        let control = Control::open(control::NAME)?;
        let decoder = std::thread::spawn(move || e.decode(rx, &watcher, control));
        let e = engine.clone();
        let network = std::thread::spawn(move || {
            while !e.stop.load(Relaxed) {
                if let Err(error) = e.receive(&tx) {
                    e.change(|s| s.problem = Some((About::Network, error.to_string())));
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
        });
        Ok(Running {
            engine,
            threads: vec![network, decoder, webcam],
        })
    }

    /// An engine that does nothing yet.
    pub(crate) fn idle(
        share: Share,
        settings: Settings,
        key: Key,
        tell: impl Fn(News) + Send + Sync + 'static,
    ) -> Res<Self> {
        Ok(Self {
            settings: Mutex::new(settings),
            status: Mutex::default(),
            share,
            whole: Share::open("Local\\PhoneCam.1.whole")?,
            want_whole: AtomicBool::new(false),
            retry_webcam: AtomicBool::new(false),
            stop_test: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            key: Mutex::new(key),
            new_key: AtomicBool::new(false),
            broken: AtomicBool::new(false),
            tell: Box::new(tell),
        })
    }

    pub(crate) fn change(&self, change: impl FnOnce(&mut Status)) {
        change(&mut self.status.lock().unwrap());
        (self.tell)(News::Status);
    }

    /// Takes a problem back once it is over.
    fn solved(&self, about: About) {
        let is = |s: &Status| s.problem.as_ref().is_some_and(|p| p.0 == about);
        if is(&self.status.lock().unwrap()) {
            self.change(|s| s.problem = None);
        }
    }

    /// Phones paired with the old key can't connect any more.
    pub fn use_key(&self, key: Key) {
        *self.key.lock().unwrap() = key;
        self.new_key.store(true, SeqCst);
    }

    pub fn key(&self) -> Key {
        *self.key.lock().unwrap()
    }

    /// Films the screen to measure the real delay up to OBS. The result goes into the status.
    pub fn test_delay(self: &Arc<Self>) {
        self.stop_test.store(false, SeqCst);
        self.change(|s| s.test = Test::Running(Instant::now()));
        let e = self.clone();
        std::thread::spawn(move || {
            let stopping = e.clone();
            let video = delay::our_video().map(|mut video| -> delay::Source {
                Box::new(move |out| match stopping.stop_test.load(Relaxed) {
                    true => Err("stopped".into()),
                    false => video(out),
                })
            });
            let result = video
                .and_then(|video| delay::measure("PhoneCam", video, TEST_SECONDS, true, |_| {}))
                .map_err(|error| error.to_string());
            if let Ok((_, p95)) = result {
                let what = e.status.lock().unwrap().info.tested_as();
                e.settings.lock().unwrap().tested = Some((p95, what));
            }
            let stopped = result.is_err() && e.stop_test.load(Relaxed);
            e.change(|s| {
                s.test = if stopped {
                    Test::None
                } else {
                    Test::Done(result)
                }
            });
        });
    }

    /// Allows or stops Windows using the phone's internet over the cable, once the user agrees.
    pub fn allow_internet(self: &Arc<Self>, cable: net::Cable, allow: bool) {
        let e = self.clone();
        self.status.lock().unwrap().asking = true;
        std::thread::spawn(move || {
            let failed = net::allow_internet(cable, allow).err();
            let networks = net::networks();
            e.change(|s| {
                s.asking = false;
                s.cable = s.phone.and_then(|phone| net::cable(&networks, phone));
                if let Some(error) = failed {
                    s.problem = Some((About::Internet, error.to_string()));
                }
            });
        });
    }

    /// Runs one search and connection after another, until the key changes or the app ends.
    fn receive(&self, tx: &std::sync::mpsc::Sender<(Event, i64)>) -> std::io::Result<()> {
        self.new_key.store(false, SeqCst);
        let typed = || {
            self.settings
                .lock()
                .unwrap()
                .address
                .trim()
                .parse::<IpAddr>()
        };
        let cable_only = Cell::new(false);
        let targets = || {
            cable_only.set(!cable_only.get());
            match typed() {
                Ok(ip) => vec![SocketAddr::new(ip, PORT)],
                Err(_) => net::targets(&net::networks(), cable_only.get()),
            }
        };
        let by_cable = Cell::new(false);
        let controls = || {
            let mut text = self.settings.lock().unwrap().for_phone();
            if by_cable.get() {
                text += &format!("\n{CABLE}");
            }
            text.into_bytes()
        };
        let mut connected = false;
        let mut started = Some(Instant::now());
        // The USB networks that were there when the phone was found another way.
        let mut tried: Option<Vec<Ipv4Addr>> = None;
        let usb = || {
            let usable = |n: &net::Network| n.usb && !n.ip.is_link_local();
            let networks = net::networks().into_iter().filter(usable);
            networks.map(|n| n.ip).collect::<Vec<_>>()
        };
        pc::run(&self.key(), targets, controls, |event| {
            match event {
                Some(Event::Connected(phone)) => {
                    connected = true;
                    net::CHANGED.store(false, SeqCst);
                    by_cable.set(net::cable(&net::networks(), phone.ip()).is_some());
                    tried = Some(usb());
                }
                Some(Event::Disconnected) => (connected, tried) = (false, None),
                _ => {}
            }
            if let Some(event) = event {
                let _ = tx.send((event, qpc()));
            }
            if started.is_some_and(|at| at.elapsed() > Duration::from_secs(2)) {
                started = None;
                self.solved(About::Network);
            }
            // A cable plugged in later takes over from Wi-Fi: search again, there first.
            let new_cable = connected
                && net::CHANGED.swap(false, SeqCst)
                && typed().is_err()
                && usb()
                    .iter()
                    .any(|ip| !tried.iter().flatten().any(|t| t == ip));
            if new_cable || self.stop.load(Relaxed) || self.new_key.load(SeqCst) {
                Next::Stop
            } else if self.broken.swap(false, Relaxed) {
                Next::Keyframe
            } else {
                Next::Go
            }
        })?;
        if connected {
            let _ = tx.send((Event::Disconnected, qpc()));
        }
        Ok(())
    }

    /// Decodes and publishes frames until the network thread ends.
    fn decode(&self, events: Receiver<(Event, i64)>, watcher: &Thread, mut control: Control) {
        // With the graphics card that was asked for when it was made.
        let mut gpu: Option<(Gpu, i64)> = None;
        let mut meter = Meter::default();
        loop {
            self.share.alive.store(qpc(), Release);
            self.serve(&mut control);
            let (event, received) = match events.recv_timeout(Duration::from_millis(100)) {
                Ok(event) => event,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
            };
            match event {
                Event::Connected(phone) => {
                    meter = Meter::default();
                    let cable = net::cable(&net::networks(), phone.ip());
                    self.change(|s| {
                        (s.phone, s.cable) = (Some(phone.ip()), cable);
                        s.lost = Lost::No;
                        s.problem = None;
                    });
                }
                Event::Disconnected => {
                    self.share.latest.store(0, SeqCst);
                    self.whole.latest.store(0, SeqCst);
                    gpu = None;
                    self.settings.lock().unwrap().forget_moment();
                    self.change(|s| {
                        (s.phone, s.cable, s.speed) = (None, None, None);
                        s.lost = if s.info.error.starts_with(CAMERA_STOPPED) {
                            Lost::Camera
                        } else {
                            Lost::Phone
                        };
                        s.info = PhoneInfo::default();
                    });
                }
                Event::Info(text) => {
                    let info = PhoneInfo::parse(&String::from_utf8_lossy(&text));
                    self.change(|s| s.info = info);
                }
                Event::Frame { .. } => match self.show(&mut gpu, event, received) {
                    Ok(Some(seen)) => {
                        watcher.unpark();
                        (self.tell)(News::Picture);
                        if let Some(speed) = meter.add(&self.share, seen) {
                            self.solved(About::Video);
                            self.change(|s| s.speed = Some(speed));
                        }
                    }
                    Ok(None) => self.broken.store(true, Relaxed),
                    Err(e) => {
                        gpu = None;
                        self.broken.store(true, Relaxed);
                        self.change(|s| s.problem = Some((About::Video, e.to_string())));
                    }
                },
            }
        }
        self.share.latest.store(0, SeqCst);
    }

    /// Follows the changes made in OBS and shows it the settings.
    fn serve(&self, control: &mut Control) {
        let asks = control.asks();
        let text = {
            let status = self.status.lock().unwrap();
            let mut settings = self.settings.lock().unwrap();
            for line in &asks {
                settings.ask(line, &status.info);
            }
            control::describe(&settings, &status)
        };
        control.show(text);
        if !asks.is_empty() {
            (self.tell)(News::Status);
        }
    }

    /// None means a fresh keyframe is needed first.
    fn show(&self, gpu: &mut Option<(Gpu, i64)>, event: Event, received: i64) -> Res<Option<Seen>> {
        let Event::Frame {
            frame,
            captured_us,
            dropped,
            ..
        } = event
        else {
            return Ok(None);
        };
        // On laptops with two graphics cards, use the one OBS uses.
        let wanted = self.share.obs_adapter.load(Relaxed);
        if gpu
            .as_ref()
            .is_none_or(|(g, tried)| wanted != 0 && wanted != *tried && wanted != g.adapter)
        {
            *gpu = Some((Gpu::new(wanted)?, wanted));
            if !frame.key {
                return Ok(None);
            }
        }
        let ticks = |us: i64| qpc() - ((now_us() - us) as f64 / 1000.0 * qpc_per_ms()) as i64;
        let times = Times {
            captured: captured_us.map_or(0, ticks),
            sent: captured_us.map_or(0, |at| ticks(at + frame.age_us as i64)),
            received,
            ..Default::default()
        };
        let view = self.settings.lock().unwrap().view;
        let bytes = frame.data.len();
        let gpu = &mut gpu.as_mut().unwrap().0;
        let shown = gpu.show(frame.data, frame.hevc, view, &self.share, times)?;
        if shown {
            // After the picture went out, so this delays nothing.
            let whole = self.want_whole.load(Relaxed).then_some(view);
            let _ = gpu.show_whole(whole, &self.whole);
        }
        Ok(Some(Seen {
            bytes,
            dropped,
            held: !shown,
        }))
    }
}

pub const TEST_SECONDS: u64 = 20;
/// What the phone says before it hangs up; MainActivity.kt writes it.
const CAMERA_STOPPED: &str = "The camera stopped";

impl PhoneInfo {
    /// Names what a delay test was for: another phone or camera mode needs its own test.
    pub fn tested_as(&self) -> String {
        format!("{} {}", self.name, self.now)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.engine.stop.store(true, SeqCst);
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

struct Seen {
    bytes: usize,
    dropped: u64,
    held: bool,
}

/// Works out where the time goes, once a second.
#[derive(Default)]
struct Meter {
    since: Option<Instant>,
    frames: u32,
    bytes: usize,
    held: u64,
}

impl Meter {
    fn add(&mut self, share: &Share, seen: Seen) -> Option<Speed> {
        self.frames += 1;
        self.bytes += seen.bytes;
        self.held += seen.held as u64;
        let since = *self.since.get_or_insert_with(Instant::now);
        let seconds = since.elapsed().as_secs_f64();
        if seconds < 1.0 {
            return None;
        }
        let latest = share.latest.load(Acquire);
        // The newest two frames may not have been drawn yet.
        let recent: Vec<Times> = (2..self.frames.min(60) as i64)
            .filter_map(|back| share.times(latest - back))
            .collect();
        let step = |from: fn(&Times) -> i64, to: fn(&Times) -> i64, p: f64| {
            let known = recent.iter().filter(|t| from(t) != 0 && to(t) != 0);
            let mut ms: Vec<f64> = known
                .map(|t| (to(t) - from(t)) as f64 / qpc_per_ms())
                .collect();
            percentile(&mut ms, p)
        };
        let speed = Speed {
            fps: self.frames as f64 / seconds,
            mbps: self.bytes as f64 * 8e-6 / seconds,
            phone: step(|t| t.captured, |t| t.sent, 0.5),
            link: step(|t| t.sent, |t| t.received, 0.5),
            pc: step(|t| t.received, |t| t.ready, 0.5),
            obs: step(|t| t.ready, |t| t.drawn, 0.5),
            total: step(|t| t.captured, |t| t.drawn, 0.5),
            total_p95: step(|t| t.captured, |t| t.drawn, 0.95),
            dropped: seen.dropped,
            held: self.held,
        };
        let held = self.held;
        *self = Self {
            since: Some(Instant::now()),
            held,
            ..Self::default()
        };
        Some(speed)
    }
}
