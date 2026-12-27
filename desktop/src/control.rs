//! The settings window in OBS: the app shows it the current settings and takes its changes.
//! Mirrors the second half of obs-plugin/share.h. The app's settings are the only real ones.

use crate::engine::Status;
use crate::settings::Settings;
use crate::share::{Plain, Shared};
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering::*, fence};

pub const NAME: &str = "Local\\PhoneCam.1.control";
const ASKS: usize = 32;
const LINE: usize = 64;
const TEXT: usize = 8192;

#[repr(C)]
pub struct Layout {
    /// Odd while `done` and `text` change.
    turn: AtomicU32,
    /// How many asks `text` already includes.
    done: AtomicU32,
    /// How many asks OBS has made. Ask n is in ask[n % ASKS].
    asks: AtomicU32,
    reserved: AtomicU32,
    ask: [[AtomicU8; LINE]; ASKS],
    text: [AtomicU8; TEXT],
}

// SAFETY: atomics in a repr(C) struct.
unsafe impl Plain for Layout {}

pub struct Control {
    memory: Shared<Layout>,
    /// How many asks were read, also when there were more than fit.
    read: u32,
    shown: String,
}

impl Control {
    pub fn open(name: &str) -> windows::core::Result<Self> {
        let memory: Shared<Layout> = Shared::open(name)?;
        // Asks from before the app started are too old to follow.
        let read = memory.asks.load(Acquire);
        let shown = String::new();
        Ok(Self {
            memory,
            read,
            shown,
        })
    }

    /// The changes made in OBS since the last call.
    pub fn asks(&mut self) -> Vec<String> {
        let m = &self.memory;
        let to = m.asks.load(Acquire);
        let new = to.wrapping_sub(self.read).min(ASKS as u32);
        self.read = to;
        (0..new)
            .rev()
            .map(|back| {
                let line = &m.ask[to.wrapping_sub(back + 1) as usize % ASKS];
                let bytes = line.iter().map(|b| b.load(Relaxed));
                let bytes: Vec<u8> = bytes.take_while(|b| *b != 0).collect();
                String::from_utf8_lossy(&bytes).into_owned()
            })
            .collect()
    }

    /// Shows OBS the settings as they are after the asks read so far.
    pub fn show(&mut self, text: String) {
        let m = &self.memory;
        if m.done.load(Relaxed) == self.read && text == self.shown {
            return;
        }
        let turn = m.turn.load(Relaxed);
        m.turn.store(turn | 1, Relaxed);
        fence(SeqCst);
        m.done.store(self.read, Relaxed);
        let bytes = text.bytes().take(TEXT - 1).chain([0]);
        for (slot, byte) in m.text.iter().zip(bytes) {
            slot.store(byte, Relaxed);
        }
        m.turn.store((turn | 1).wrapping_add(1), SeqCst);
        self.shown = text;
    }
}

/// The current settings, then after the line `phone=` what there is to choose from.
pub fn describe(s: &Settings, status: &Status) -> String {
    let camera = status.info.camera(&s.camera);
    let known = camera.is_some_and(|c| c.modes.contains(&s.size));
    let aspect = s.view.aspect.map(|(w, h)| format!("{w}:{h}"));
    let mut text = format!(
        "camera={}\nsize={}\nzoom={:.2}\nbrightness={}\ntorch={}\nlock_focus={}\n\
         lock_exposure={}\naspect={}\nmirror={}\nturns={}\nphone={}\nby={}\nnow={}",
        camera.map_or("", |c| &c.id),
        if known { &s.size } else { "auto" },
        s.zoom,
        s.brightness,
        s.torch as u8,
        s.lock_focus as u8,
        s.lock_exposure as u8,
        aspect.as_deref().unwrap_or("full"),
        s.view.mirror as u8,
        s.view.turns,
        status.info.name,
        if status.cable.is_some() {
            "cable"
        } else {
            "Wi-Fi"
        },
        status.info.now.split(' ').next().unwrap_or_default(),
    );
    for c in &status.info.cameras {
        text += &format!(
            "\nlens={};{};{};{};{};{};{};{}",
            c.id,
            c.name,
            c.torch as u8,
            c.zoom.0,
            c.zoom.1,
            c.brightness.0,
            c.brightness.1,
            c.modes.join(","),
        );
    }
    text
}

#[test]
fn asks_arrive_once_and_in_order() {
    use std::mem::offset_of;
    assert_eq!(offset_of!(Layout, ask), 16);
    assert_eq!(offset_of!(Layout, text), 16 + 32 * 64);
    assert_eq!(size_of::<Layout>(), 16 + 32 * 64 + 8192);

    let name = "Local\\PhoneCam.test.control";
    let obs: Shared<Layout> = Shared::open(name).unwrap();
    let ask = |line: &str| {
        let n = obs.asks.load(Relaxed);
        for (slot, b) in obs.ask[n as usize % ASKS]
            .iter()
            .zip(line.bytes().chain([0]))
        {
            slot.store(b, Relaxed);
        }
        obs.asks.store(n + 1, Release);
    };
    ask("too=old");
    let mut control = Control::open(name).unwrap();
    assert!(control.asks().is_empty());
    ask("zoom=2.00");
    ask("torch=1");
    assert_eq!(control.asks(), ["zoom=2.00", "torch=1"]);
    control.show("zoom=2.00".into());
    assert!(control.asks().is_empty());
    assert_eq!((obs.turn.load(Relaxed), obs.done.load(Relaxed)), (2, 3));
    // More than fits: the newest count, and nothing comes twice.
    for i in 0..40 {
        ask(&format!("zoom={i}"));
    }
    let asks = control.asks();
    assert!(control.asks().is_empty());
    assert_eq!((asks.len(), asks[31].as_str()), (32, "zoom=39"));
}
