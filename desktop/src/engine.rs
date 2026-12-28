//! Everything behind the window: finds the phone, decodes its video, shares it with OBS and the
//! webcam, and keeps a status for the window to show.

use crate::control::{self, Control};
use crate::gpu::Gpu;
use crate::phones::{self, Phones};
use crate::settings::{Link, PhoneInfo, Settings};
use crate::share::{Share, Times};
use crate::stats::{percentile, qpc, qpc_per_ms};
use crate::{Res, delay, net, webcam};
use phonecam_core::crypto::{CABLE_KEY, Key};
use phonecam_core::pc::{self, Event, Look, Next};
use phonecam_core::phone::CABLE;
use phonecam_core::{PORT, now_us};
use std::cell::{Cell, RefCell};
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::thread::{JoinHandle, Thread};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Status {
    /// The phone's address while it is connected.
    pub phone: Option<IpAddr>,
    /// Which of the paired phones that is.
    pub who: Option<Key>,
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
    /// The name of an unpaired phone on the cable that asks to be paired.
    pub meets: Option<String>,
    /// The user said yes to it.
    pub pairing: bool,
    /// A phone hangs on this PC's USB. Only looked at while pairing.
    pub plugged: bool,
    /// The phone was asked to show its tethering settings, to go on over the cable.
    pub moving: bool,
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
    pub phones: Mutex<Phones>,
    /// The window shows how to pair, so a new phone may take over from the one in use.
    pub wants_new: AtomicBool,
    /// The user said no to the phone on the cable. It isn't offered again until this is cleared.
    pub declined: AtomicBool,
    /// Which request to show the tethering settings the phone gets; 0 for none.
    tether: AtomicU64,
    /// Ends this search or connection and starts a new one.
    pub(crate) again: AtomicBool,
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
        phones: Phones,
        tell: impl Fn(News) + Send + Sync + 'static,
    ) -> Res<Running> {
        let engine = Arc::new(Self::idle(share, settings, phones, tell)?);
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
        phones: Phones,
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
            phones: Mutex::new(phones),
            wants_new: AtomicBool::new(false),
            declined: AtomicBool::new(false),
            tether: AtomicU64::new(0),
            again: AtomicBool::new(false),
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

    /// Changes the paired phones and saves them.
    fn remember(&self, change: impl FnOnce(&mut Phones) -> bool) {
        let mut phones = self.phones.lock().unwrap();
        if change(&mut phones)
            && let Err(e) = phones.save()
        {
            drop(phones);
            self.change(|s| s.problem = Some((About::Settings, e.to_string())));
        }
    }

    /// Forgets one phone, or all of them. If it is connected, it is let go.
    pub fn forget(&self, which: Option<Key>) -> Res<()> {
        self.phones.lock().unwrap().forget(which)?;
        let who = self.status.lock().unwrap().who;
        if which.is_none() || which == who {
            self.again.store(true, SeqCst);
        }
        Ok(())
    }

    /// The user's answer to the phone on the cable that asks to be paired.
    pub fn pair(&self, yes: bool) {
        self.declined.store(!yes, SeqCst);
        if yes {
            self.change(|s| s.pairing = true);
        } else {
            self.again.store(true, SeqCst);
        }
    }

    /// Asks the phone to show its tethering settings, or takes that back. The cable itself is
    /// noticed as soon as it works.
    pub fn move_to_cable(&self, go: bool) {
        // A new number each time, also after a restart: the phone acts on each only once.
        self.tether
            .store(if go { phones::now() } else { 0 }, SeqCst);
        self.change(|s| s.moving = go);
    }

    /// After the user chose another way to the phone.
    pub fn use_link(&self, link: Link) {
        let status = self.status.lock().unwrap();
        let fits = match link {
            Link::Auto => true, // the cable takes over by itself, see `receive`
            Link::Cable => status.cable.is_some(),
            Link::Wifi => status.cable.is_none(),
        };
        if !fits {
            self.again.store(true, SeqCst);
        }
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

    /// Runs one search and connection after another, until something else is wanted or the app ends.
    fn receive(&self, tx: &std::sync::mpsc::Sender<(Event, i64)>) -> std::io::Result<()> {
        self.again.store(false, SeqCst);
        let link = || {
            let s = self.settings.lock().unwrap();
            // A typed address is used as it is; only the cable has none that could be known.
            let typed = s.address.trim().parse::<IpAddr>().ok();
            (s.link, typed.filter(|_| s.link != Link::Cable))
        };
        // An unpaired phone on the cable is connected: it asks to be paired and sends no video.
        let meeting = Cell::new(false);
        let connected = Cell::new(None);
        let by_cable = Cell::new(false);
        // Where the connected phone may be on a cable. Looked up again when an address changes, not
        // each time, because that would hold up the video.
        let on_cable = RefCell::new(vec![]);
        let looks = |streams: bool| {
            let pairs = self.wants_new.load(Relaxed);
            let mut looks = vec![];
            if streams {
                if meeting.get() {
                    return looks;
                }
                // The cable takes over from Wi-Fi, whether it came later or only answered later.
                if let Some(key) = connected.get()
                    && !by_cable.get()
                    && link() == (Link::Auto, None)
                {
                    if net::CHANGED.swap(false, SeqCst) {
                        *on_cable.borrow_mut() = net::tethered(&net::networks());
                    }
                    let at = on_cable.borrow().clone();
                    looks.push(Look { key, at });
                }
                if !pairs {
                    return looks;
                }
            }
            let networks = net::networks();
            let phones = net::tethered(&networks);
            let plugged = pairs && (!phones.is_empty() || net::plugged());
            if self.status.lock().unwrap().plugged != plugged {
                self.change(|s| s.plugged = plugged);
            }
            let (link, typed) = link();
            let at = match typed {
                Some(ip) => vec![SocketAddr::new(ip, PORT)],
                None => net::targets(&networks, link),
            };
            let known = self.phones.lock().unwrap();
            let paired = known.list.iter().map(|p| p.key).filter(|_| !streams);
            let look = |key| Look {
                key,
                at: at.clone(),
            };
            looks.extend(paired.chain([known.next]).map(look));
            // After the paired ones, so that a phone that is paired already answers to its own key.
            if (pairs || link != Link::Wifi) && !self.declined.load(Relaxed) {
                looks.push(Look {
                    key: CABLE_KEY,
                    at: phones,
                });
            }
            looks
        };
        let (id, next) = {
            let phones = self.phones.lock().unwrap();
            (phones.id.clone(), phones.next)
        };
        let next = Cell::new(next);
        let me = format!("pc={}\npcid={id}", phones::pc_name());
        let controls = || {
            let mut text = me.clone();
            if meeting.get() {
                if self.status.lock().unwrap().pairing {
                    text += &format!("\nkey={}", phones::to_hex(&next.get()));
                }
                return text.into_bytes();
            }
            text = format!("{}\n{text}", self.settings.lock().unwrap().for_phone());
            if by_cable.get() {
                text += &format!("\n{CABLE}");
            }
            let tether = self.tether.load(Relaxed);
            if tether != 0 {
                text += &format!("\ntether={tether}");
            }
            text.into_bytes()
        };
        let mut started = Some(Instant::now());
        let left = |key: Option<Key>| {
            if let Some(key) = key {
                let cable = by_cable.get();
                self.remember(|p| {
                    p.used(key, cable, phones::now());
                    true
                });
            }
        };
        pc::run(looks, controls, |event| {
            let mut event = event;
            match &event {
                Some(Event::Connected(_, key)) if *key == CABLE_KEY => {
                    meeting.set(true);
                    next.set(self.phones.lock().unwrap().next);
                    self.change(|s| (s.meets, s.pairing) = (Some(String::new()), false));
                    event = None;
                }
                Some(Event::Info(text)) if meeting.get() => {
                    let info = PhoneInfo::parse(&String::from_utf8_lossy(text));
                    self.change(|s| s.meets = Some(info.name));
                    event = None;
                }
                Some(_) if meeting.get() => {
                    if matches!(event, Some(Event::Disconnected)) {
                        meeting.set(false);
                        self.change(|s| s.meets = None);
                    }
                    event = None;
                }
                Some(Event::Connected(phone, key)) => {
                    connected.set(Some(*key));
                    net::CHANGED.store(false, SeqCst);
                    let networks = net::networks();
                    let cable = net::cable(&networks, phone.ip()).is_some();
                    by_cable.set(cable);
                    *on_cable.borrow_mut() = net::tethered(&networks);
                    self.tether.store(0, SeqCst);
                    self.remember(|p| {
                        p.used(*key, cable, phones::now());
                        true
                    });
                }
                Some(Event::Info(text)) => {
                    let info = PhoneInfo::parse(&String::from_utf8_lossy(text));
                    if let Some(key) = connected.get() {
                        self.remember(|p| p.named(key, &info.id, &info.name));
                    }
                }
                Some(Event::Disconnected) => {
                    left(connected.take());
                }
                _ => {}
            }
            if let Some(event) = event {
                let _ = tx.send((event, qpc()));
            }
            if started.is_some_and(|at| at.elapsed() > Duration::from_secs(2)) {
                started = None;
                self.solved(About::Network);
            }
            if self.stop.load(Relaxed) || self.again.load(SeqCst) {
                Next::Stop
            } else if self.broken.swap(false, Relaxed) {
                Next::Keyframe
            } else {
                Next::Go
            }
        })?;
        if meeting.get() {
            self.change(|s| s.meets = None);
        }
        if connected.get().is_some() {
            left(connected.take());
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
                Event::Connected(phone, key) => {
                    meter = Meter::default();
                    let cable = net::cable(&net::networks(), phone.ip());
                    self.change(|s| {
                        (s.phone, s.cable) = (Some(phone.ip()), cable);
                        (s.who, s.moving) = (Some(key), false);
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
                        s.who = None;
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
