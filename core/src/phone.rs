//! The phone's end: answers a paired PC and sends it video.

use crate::crypto::{self, Key, OVERHEAD, Replay, Session};
use crate::now_us;
use crate::packet::{MAX_MESSAGE, MAX_PARTS, Message, PART, Part};
use std::collections::VecDeque;
use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// The PC pings five times a second; this much silence means it is gone.
const GONE_US: i64 = 2_000_000;
/// Sent frames kept in case parts get lost.
const KEEP: usize = 8;
/// Hellos from one PC can arrive over both cable and Wi-Fi, so a few answers may be open.
const PENDING: usize = 4;
/// Phones collect packets for a USB cable into batches and hold an unfinished one for about
/// 10 ms. This many tiny packets after each frame push its end out. Two were enough on a Galaxy
/// A21s; the PC ignores them.
const FLUSH: usize = 4;
/// The line in the PC's settings that says it is connected by cable.
pub const CABLE: &str = "cable=1";

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Connected(SocketAddr),
    Disconnected,
    /// The PC needs a keyframe.
    Keyframe,
    /// The PC wants these camera settings. Comes after every connection and on every change.
    Controls(Vec<u8>),
}

struct Peer {
    session: Session,
    address: SocketAddr,
}

struct Sent {
    id: u32,
    key: bool,
    hevc: bool,
    captured_us: i64,
    age_us: u32,
    data: Vec<u8>,
}

#[derive(Default)]
struct History {
    next: u32,
    frames: VecDeque<Sent>,
}

struct Shared {
    socket: UdpSocket,
    peer: Mutex<Option<Arc<Peer>>>,
    history: Mutex<History>,
    info: Mutex<Vec<u8>>,
    cable: AtomicBool,
    stop: AtomicBool,
}

pub struct Phone {
    shared: Arc<Shared>,
    events: Mutex<Receiver<Event>>,
    thread: Option<JoinHandle<()>>,
}

impl Phone {
    pub fn open(key: Key, address: impl std::net::ToSocketAddrs) -> io::Result<Self> {
        let socket = UdpSocket::bind(address)?;
        socket.set_read_timeout(Some(Duration::from_millis(200)))?;
        // A stuck network must not hold up the encoder; the frame is given up instead.
        socket.set_write_timeout(Some(Duration::from_millis(10)))?;
        let shared = Arc::new(Shared {
            socket,
            peer: Mutex::default(),
            history: Mutex::default(),
            info: Mutex::default(),
            cable: AtomicBool::new(false),
            stop: AtomicBool::new(false),
        });
        let (tx, rx) = channel();
        let thread = {
            let shared = shared.clone();
            std::thread::spawn(move || shared.receive(&key, &tx))
        };
        Ok(Self {
            shared,
            events: Mutex::new(rx),
            thread: Some(thread),
        })
    }

    pub fn address(&self) -> io::Result<SocketAddr> {
        self.shared.socket.local_addr()
    }

    pub fn next_event(&self, wait: Duration) -> Option<Event> {
        self.events.lock().unwrap().recv_timeout(wait).ok()
    }

    /// What to tell the PC about this phone's cameras, at most `PART` bytes.
    pub fn set_info(&self, text: Vec<u8>) {
        if text.len() <= PART {
            *self.shared.info.lock().unwrap() = text;
        }
    }

    /// Sends one encoded frame, captured `age_us` ago. Does nothing without a PC.
    pub fn send(&self, data: &[u8], age_us: i64, key: bool, hevc: bool) {
        let Some(peer) = self.shared.peer.lock().unwrap().clone() else {
            return;
        };
        if data.is_empty() || data.len() > PART * MAX_PARTS as usize {
            return;
        }
        let frame = {
            let mut history = self.shared.history.lock().unwrap();
            let id = history.next;
            history.next += 1;
            // Reuse the oldest frame's memory.
            let mut buffer = if history.frames.len() == KEEP {
                history.frames.pop_front().unwrap().data
            } else {
                vec![]
            };
            buffer.clear();
            buffer.extend_from_slice(data);
            let sent = Sent {
                id,
                key,
                hevc,
                captured_us: now_us() - age_us,
                age_us: u32::try_from(age_us).unwrap_or(0),
                data: buffer,
            };
            let header = sent.header();
            history.frames.push_back(sent);
            header
        };
        let mut out = Out::default();
        for (index, data) in (0..).zip(data.chunks(PART)) {
            let part = Message::Part(Part {
                index,
                data,
                ..frame
            });
            if out.send(&self.shared.socket, &peer, &part).is_err() {
                return; // the PC will ask for the rest
            }
        }
        self.shared.flush(&peer);
    }
}

impl Sent {
    fn header(&self) -> Part<'static> {
        Part {
            frame: self.id,
            index: 0,
            count: self.data.len().div_ceil(PART) as u16,
            key: self.key,
            hevc: self.hevc,
            captured_us: self.captured_us,
            age_us: self.age_us,
            data: &[],
        }
    }
}

impl Drop for Phone {
    fn drop(&mut self) {
        if let Some(peer) = self.shared.peer.lock().unwrap().take() {
            let _ = Out::default().send(&self.shared.socket, &peer, &Message::Bye);
        }
        self.shared.stop.store(true, Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Reused buffers for sending.
#[derive(Default)]
struct Out {
    plain: Vec<u8>,
    packet: Vec<u8>,
}

impl Out {
    fn send(&mut self, socket: &UdpSocket, peer: &Peer, message: &Message) -> io::Result<()> {
        message.write(&mut self.plain);
        peer.session.seal(&self.plain, &mut self.packet);
        socket.send_to(&self.packet, peer.address).map(|_| ())
    }
}

impl Shared {
    fn flush(&self, peer: &Peer) {
        if self.cable.load(Relaxed) {
            for _ in 0..FLUSH {
                let _ = self.socket.send_to(&[0], peer.address);
            }
        }
    }

    fn receive(&self, key: &Key, events: &Sender<Event>) {
        let mut pending: VecDeque<(Arc<Peer>, Replay)> = VecDeque::new();
        let mut seen = Replay::default();
        let mut heard = 0;
        let mut controls = None;
        let mut packet = [0; MAX_MESSAGE + OVERHEAD];
        let (mut plain, mut out) = (vec![], Out::default());
        while !self.stop.load(Relaxed) {
            let got = self.socket.recv_from(&mut packet);
            let current = self.peer.lock().unwrap().clone();
            if current.is_some() && now_us() - heard > GONE_US {
                *self.peer.lock().unwrap() = None;
                let _ = events.send(Event::Disconnected);
            }
            let Ok((n, from)) = got else {
                continue; // timeout, or an error left over from an earlier send
            };
            let packet = &packet[..n];
            if let Some((session, reply)) = crypto::answer(key, packet) {
                // Not used until its first valid packet, so a replayed hello changes nothing.
                if self.socket.send_to(&reply, from).is_ok() {
                    pending.truncate(PENDING - 1);
                    let address = from;
                    pending.push_front((Arc::new(Peer { session, address }), Replay::default()));
                }
                continue;
            }
            let known = current
                .filter(|p| p.address == from)
                .filter(|p| p.session.open(packet, &mut seen, &mut plain).is_some());
            let peer = match known {
                Some(peer) => peer,
                None => {
                    let Some(at) = pending.iter_mut().position(|(p, seen)| {
                        p.address == from && p.session.open(packet, seen, &mut plain).is_some()
                    }) else {
                        continue;
                    };
                    let (peer, replay) = pending.remove(at).unwrap();
                    pending.clear();
                    seen = replay;
                    controls = None;
                    *self.history.lock().unwrap() = History::default();
                    *self.peer.lock().unwrap() = Some(peer.clone());
                    let _ = events.send(Event::Connected(from));
                    peer
                }
            };
            heard = now_us();
            match Message::read(&plain) {
                Some(Message::Ping { sent_us }) => {
                    let phone_us = now_us();
                    let pong = Message::Pong { sent_us, phone_us };
                    let _ = out.send(&self.socket, &peer, &pong);
                    let info = self.info.lock().unwrap();
                    if !info.is_empty() {
                        let _ = out.send(&self.socket, &peer, &Message::State(&info));
                    }
                }
                Some(Message::Ask { frame, parts }) => self.resend(&peer, &mut out, frame, &parts),
                Some(Message::Keyframe) => {
                    let _ = events.send(Event::Keyframe);
                }
                Some(Message::State(text)) if controls.as_deref() != Some(text) => {
                    controls = Some(text.to_vec());
                    let mut lines = text.split(|b| *b == b'\n');
                    self.cable
                        .store(lines.any(|l| l == CABLE.as_bytes()), Relaxed);
                    let _ = events.send(Event::Controls(text.to_vec()));
                }
                Some(Message::Bye) => {
                    *self.peer.lock().unwrap() = None;
                    let _ = events.send(Event::Disconnected);
                }
                _ => {}
            }
        }
    }

    fn resend(&self, peer: &Peer, out: &mut Out, frame: u32, parts: &[u16]) {
        let history = self.history.lock().unwrap();
        let Some(sent) = history.frames.iter().find(|f| f.id == frame) else {
            return;
        };
        for (index, data) in (0..).zip(sent.data.chunks(PART)) {
            if parts.is_empty() || parts.contains(&index) {
                let part = Message::Part(Part {
                    index,
                    data,
                    ..sent.header()
                });
                if out.send(&self.socket, peer, &part).is_err() {
                    return;
                }
            }
        }
        self.flush(peer);
    }
}
