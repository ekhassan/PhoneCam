//! The PC's end: finds a paired phone, keeps the link alive and hands over whole frames.

use crate::clock::Clock;
use crate::crypto::{Hello, Key, OVERHEAD, Replay, Session};
use crate::now_us;
use crate::packet::{MAX_MESSAGE, Message};
use crate::reassembly::{Frame, Reassembler, Request};
use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::time::Duration;

const HELLO_EVERY_US: i64 = 500_000;
const PING_EVERY_US: i64 = 200_000;
const GONE_US: i64 = 2_000_000;

#[derive(Debug)]
pub enum Event {
    /// The phone that has this key. It may come while another one is connected.
    Connected(SocketAddr, Key),
    Disconnected,
    /// The phone described its cameras or its current mode anew.
    Info(Vec<u8>),
    Frame {
        frame: Frame,
        /// Start of the frame's exposure on the PC's clock, once the clocks are matched.
        captured_us: Option<i64>,
        round_trip_us: Option<i64>,
        /// Frames given up since the connection started.
        dropped: u64,
    },
}

/// What the event handler wants next.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Next {
    Go,
    /// The decoder lost its place; ask the phone for a keyframe.
    Keyframe,
    Stop,
}

/// A phone to look for: its key, and where it may be, usually broadcast addresses.
pub struct Look {
    pub key: Key,
    pub at: Vec<SocketAddr>,
}

/// Runs until `handle` returns `Next::Stop`. It is called for every event and at least every
/// 100 ms with `None`. `looks` is asked twice a second whom to look for; the first to answer is
/// used. It is told whether a phone is connected: then it should name only those that may take
/// over. `controls` gives the camera settings the phone should use, at most `PART` bytes.
pub fn run(
    looks: impl Fn(bool) -> Vec<Look>,
    controls: impl Fn() -> Vec<u8>,
    mut handle: impl FnMut(Option<Event>) -> Next,
) -> io::Result<()> {
    let socket = UdpSocket::bind("0.0.0.0:0")?;
    socket.set_broadcast(true)?;
    let mut next = None;
    loop {
        let found = match next.take() {
            Some(found) => Some(found),
            None => find(&socket, &looks, &mut handle)?,
        };
        let Some(Found {
            session,
            phone,
            key,
        }) = found
        else {
            return Ok(());
        };
        let end = if handle(Some(Event::Connected(phone, key))) == Next::Stop {
            End::Stop
        } else {
            stream(&socket, &session, phone, &looks, &controls, &mut handle)?
        };
        if !matches!(end, End::Gone) {
            let _ = send(&socket, &session, phone, &Message::Bye);
        }
        if matches!(end, End::Stop) || handle(Some(Event::Disconnected)) == Next::Stop {
            return Ok(());
        }
        if let End::Other(found) = end {
            next = Some(found);
        }
    }
}

struct Found {
    session: Session,
    phone: SocketAddr,
    key: Key,
}

/// Why a connection is over.
enum End {
    Stop,
    Gone,
    /// Another phone takes over.
    Other(Found),
}

/// The hellos that wait for an answer.
#[derive(Default)]
struct Search(Vec<(Key, Hello)>);

impl Search {
    fn send(&mut self, socket: &UdpSocket, looks: Vec<Look>) -> io::Result<()> {
        self.0.clear();
        for look in looks {
            let (hello, bytes) = Hello::new(&look.key).map_err(io::Error::other)?;
            for target in look.at {
                let _ = socket.send_to(&bytes, target); // some adapters refuse broadcasts
            }
            self.0.push((look.key, hello));
        }
        Ok(())
    }

    fn found(&mut self, packet: &[u8], phone: SocketAddr) -> io::Result<Option<Found>> {
        let Some(i) = self.0.iter_mut().position(|(_, h)| h.accepts(packet)) else {
            return Ok(None);
        };
        let (key, hello) = self.0.swap_remove(i);
        let session = hello.finish().map_err(io::Error::other)?;
        Ok(Some(Found {
            session,
            phone,
            key,
        }))
    }
}

fn find(
    socket: &UdpSocket,
    looks: &impl Fn(bool) -> Vec<Look>,
    handle: &mut impl FnMut(Option<Event>) -> Next,
) -> io::Result<Option<Found>> {
    let mut packet = [0; MAX_MESSAGE + OVERHEAD];
    socket.set_read_timeout(Some(Duration::from_millis(100)))?;
    let mut search = Search::default();
    loop {
        search.send(socket, looks(false))?;
        let sent = now_us();
        while now_us() - sent < HELLO_EVERY_US {
            if let Ok((n, from)) = socket.recv_from(&mut packet)
                && let Some(found) = search.found(&packet[..n], from)?
            {
                return Ok(Some(found));
            }
            if handle(None) == Next::Stop {
                return Ok(None);
            }
        }
    }
}

fn send(
    socket: &UdpSocket,
    session: &Session,
    to: SocketAddr,
    message: &Message,
) -> io::Result<()> {
    let (mut plain, mut packet) = (vec![], vec![]);
    message.write(&mut plain);
    session.seal(&plain, &mut packet);
    socket.send_to(&packet, to).map(|_| ())
}

fn stream(
    socket: &UdpSocket,
    session: &Session,
    phone: SocketAddr,
    looks: &impl Fn(bool) -> Vec<Look>,
    controls: &impl Fn() -> Vec<u8>,
    handle: &mut impl FnMut(Option<Event>) -> Next,
) -> io::Result<End> {
    let mut packet = [0; MAX_MESSAGE + OVERHEAD];
    let (mut plain, mut seen) = (vec![], Replay::default());
    let mut clock = Clock::default();
    let mut frames = Reassembler::default();
    let (mut heard, mut pinged, mut told) = (now_us(), i64::MIN / 2, now_us());
    let mut wait = None;
    let (mut wanted, mut info) = (vec![], vec![]);
    let (mut search, mut looked) = (Search::default(), now_us());
    loop {
        let want = Duration::from_millis(if frames.busy() { 2 } else { 50 });
        if wait != Some(want) {
            socket.set_read_timeout(Some(want))?;
            wait = Some(want);
        }
        let got = socket.recv_from(&mut packet);
        let now = now_us();
        if let Ok((n, from)) = got
            && let Some(other) = search.found(&packet[..n], from)?
        {
            return Ok(End::Other(other));
        }
        if now - looked > HELLO_EVERY_US {
            looked = now;
            search.send(socket, looks(true))?;
        }
        if let Ok((n, from)) = got
            && from == phone
            && session.open(&packet[..n], &mut seen, &mut plain).is_some()
        {
            heard = now;
            match Message::read(&plain) {
                Some(Message::Part(part)) => frames.push(&part, now),
                Some(Message::Pong { sent_us, phone_us }) => clock.add(sent_us, phone_us, now),
                Some(Message::Bye) => return Ok(End::Gone),
                Some(Message::State(text)) if text != info => {
                    info = text.to_vec();
                    if handle(Some(Event::Info(info.clone()))) == Next::Stop {
                        return Ok(End::Stop);
                    }
                }
                _ => {}
            }
        }
        while let Some(frame) = frames.pop() {
            told = now;
            let event = Event::Frame {
                captured_us: clock.to_pc(frame.captured_us),
                round_trip_us: clock.round_trip_us(),
                dropped: frames.dropped,
                frame,
            };
            match handle(Some(event)) {
                Next::Go => {}
                Next::Keyframe => frames.reset(),
                Next::Stop => return Ok(End::Stop),
            }
        }
        if now - told > 100_000 {
            told = now;
            match handle(None) {
                Next::Go => {}
                Next::Keyframe => frames.reset(),
                Next::Stop => return Ok(End::Stop),
            }
        }
        for request in frames.requests(now) {
            let message = match request {
                Request::Parts { frame, parts } => Message::Ask { frame, parts },
                Request::Keyframe => Message::Keyframe,
            };
            let _ = send(socket, session, phone, &message);
        }
        let due = now - pinged > PING_EVERY_US;
        if due {
            pinged = now;
            let _ = send(socket, session, phone, &Message::Ping { sent_us: now });
        }
        // At once after a change, and with every ping in case it got lost.
        let latest = controls();
        if due || latest != wanted {
            wanted = latest;
            let _ = send(socket, session, phone, &Message::State(&wanted));
        }
        if now - heard > GONE_US {
            return Ok(End::Gone);
        }
    }
}
