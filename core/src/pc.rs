//! The PC's end: finds the paired phone, keeps the link alive and hands over whole frames.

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
    Connected(SocketAddr),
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

/// Runs until `handle` returns `Next::Stop`. It is called for every event and at least every
/// 100 ms with `None`. `targets` lists where the phone may be, usually broadcast addresses.
/// `controls` gives the camera settings the phone should use, at most `PART` bytes.
pub fn run(
    key: &Key,
    targets: impl Fn() -> Vec<SocketAddr>,
    controls: impl Fn() -> Vec<u8>,
    mut handle: impl FnMut(Option<Event>) -> Next,
) -> io::Result<()> {
    let socket = UdpSocket::bind("0.0.0.0:0")?;
    socket.set_broadcast(true)?;
    loop {
        let Some((session, phone)) = find(&socket, key, &targets, &mut handle)? else {
            return Ok(());
        };
        if handle(Some(Event::Connected(phone))) == Next::Stop
            || !stream(&socket, &session, phone, &controls, &mut handle)?
        {
            let _ = send(&socket, &session, phone, &Message::Bye);
            return Ok(());
        }
        if handle(Some(Event::Disconnected)) == Next::Stop {
            return Ok(());
        }
    }
}

fn find(
    socket: &UdpSocket,
    key: &Key,
    targets: &impl Fn() -> Vec<SocketAddr>,
    handle: &mut impl FnMut(Option<Event>) -> Next,
) -> io::Result<Option<(Session, SocketAddr)>> {
    let mut packet = [0; MAX_MESSAGE + OVERHEAD];
    socket.set_read_timeout(Some(Duration::from_millis(100)))?;
    loop {
        let (mut hello, bytes) = Hello::new(key).map_err(io::Error::other)?;
        for target in targets() {
            let _ = socket.send_to(&bytes, target); // some adapters refuse broadcasts
        }
        let sent = now_us();
        while now_us() - sent < HELLO_EVERY_US {
            if let Ok((n, from)) = socket.recv_from(&mut packet)
                && hello.accepts(&packet[..n])
            {
                return Ok(Some((hello.finish().map_err(io::Error::other)?, from)));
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

/// Returns false when asked to stop, true when the phone is gone.
fn stream(
    socket: &UdpSocket,
    session: &Session,
    phone: SocketAddr,
    controls: &impl Fn() -> Vec<u8>,
    handle: &mut impl FnMut(Option<Event>) -> Next,
) -> io::Result<bool> {
    let mut packet = [0; MAX_MESSAGE + OVERHEAD];
    let (mut plain, mut seen) = (vec![], Replay::default());
    let mut clock = Clock::default();
    let mut frames = Reassembler::default();
    let (mut heard, mut pinged, mut told) = (now_us(), i64::MIN / 2, now_us());
    let mut wait = None;
    let (mut wanted, mut info) = (vec![], vec![]);
    loop {
        let want = Duration::from_millis(if frames.busy() { 2 } else { 50 });
        if wait != Some(want) {
            socket.set_read_timeout(Some(want))?;
            wait = Some(want);
        }
        let got = socket.recv_from(&mut packet);
        let now = now_us();
        if let Ok((n, from)) = got
            && from == phone
            && session.open(&packet[..n], &mut seen, &mut plain).is_some()
        {
            heard = now;
            match Message::read(&plain) {
                Some(Message::Part(part)) => frames.push(&part, now),
                Some(Message::Pong { sent_us, phone_us }) => clock.add(sent_us, phone_us, now),
                Some(Message::Bye) => return Ok(true),
                Some(Message::State(text)) if text != info => {
                    info = text.to_vec();
                    if handle(Some(Event::Info(info.clone()))) == Next::Stop {
                        return Ok(false);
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
                Next::Stop => return Ok(false),
            }
        }
        if now - told > 100_000 {
            told = now;
            match handle(None) {
                Next::Go => {}
                Next::Keyframe => frames.reset(),
                Next::Stop => return Ok(false),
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
            return Ok(true);
        }
    }
}
