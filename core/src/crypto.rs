//! Encryption: one Noise handshake with the key from the QR code, then a numbered,
//! authenticated packet for everything else.
//!
//! The PC's first handshake packet is also how it finds the phone: it is broadcast, and only
//! a phone holding the same key can read it. Anyone else gets no answer.

use snow::{Builder, HandshakeState, StatelessTransportState};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

pub type Key = [u8; 32];

/// For the first meeting over a USB cable, where there is no code to scan. Everybody knows it, so
/// it proves nothing: each end has to make sure of the cable and ask its user before it gives or
/// takes a real key, and no video goes over it.
pub const CABLE_KEY: Key = *b"PhoneCam pairing over USB cable!";

/// A new random key for one phone.
pub fn new_key() -> Key {
    let mut key = [0; 32];
    getrandom::fill(&mut key).expect("the system has random numbers");
    key
}

const PATTERN: &str = "Noise_NNpsk0_25519_ChaChaPoly_BLAKE2s";
/// Mixed into the handshake, so different versions don't connect by accident.
const PROLOGUE: &[u8] = b"phonecam 1";

pub const HELLO: u8 = 1;
pub const WELCOME: u8 = 2;
pub const DATA: u8 = 3;
/// Bytes a data packet adds: type, number and authentication tag.
pub const OVERHEAD: usize = 1 + 8 + 16;

fn builder(key: &Key) -> Builder<'_> {
    Builder::new(PATTERN.parse().expect("valid pattern"))
        .prologue(PROLOGUE)
        .and_then(|b| b.psk(0, key))
        .expect("each is set once")
}

/// The PC's side of a handshake that is waiting for its answer.
pub struct Hello(HandshakeState);

impl Hello {
    /// Returns the handshake and the packet to broadcast.
    pub fn new(key: &Key) -> Result<(Self, Vec<u8>), snow::Error> {
        let mut state = builder(key).build_initiator()?;
        let mut packet = vec![0; 128];
        packet[0] = HELLO;
        let n = state.write_message(&[], &mut packet[1..])?;
        packet.truncate(1 + n);
        Ok((Self(state), packet))
    }

    pub fn accepts(&mut self, packet: &[u8]) -> bool {
        packet.first() == Some(&WELCOME)
            && self.0.read_message(&packet[1..], &mut [0; 64]).is_ok()
            && self.0.is_handshake_finished()
    }

    pub fn finish(self) -> Result<Session, snow::Error> {
        Session::new(self.0)
    }
}

/// The phone's side: answers a hello made with the same key.
pub fn answer(key: &Key, packet: &[u8]) -> Option<(Session, Vec<u8>)> {
    if packet.first() != Some(&HELLO) {
        return None;
    }
    let mut state = builder(key).build_responder().ok()?;
    state.read_message(&packet[1..], &mut [0; 64]).ok()?;
    let mut reply = vec![0; 128];
    reply[0] = WELCOME;
    let n = state.write_message(&[], &mut reply[1..]).ok()?;
    reply.truncate(1 + n);
    Some((Session::new(state).ok()?, reply))
}

pub struct Session {
    state: StatelessTransportState,
    sent: AtomicU64,
}

impl Session {
    fn new(state: HandshakeState) -> Result<Self, snow::Error> {
        Ok(Self {
            state: state.into_stateless_transport_mode()?,
            sent: AtomicU64::new(0),
        })
    }

    /// Encrypts `plain` into `out` as a full packet.
    pub fn seal(&self, plain: &[u8], out: &mut Vec<u8>) {
        let number = self.sent.fetch_add(1, Relaxed);
        out.clear();
        out.resize(plain.len() + OVERHEAD, 0);
        out[0] = DATA;
        out[1..9].copy_from_slice(&number.to_le_bytes());
        self.state
            .write_message(number, plain, &mut out[9..])
            .expect("messages are far below the size limit");
    }

    /// Decrypts a packet, once. Changed, repeated and foreign packets give `None`.
    pub fn open(&self, packet: &[u8], seen: &mut Replay, out: &mut Vec<u8>) -> Option<()> {
        let (&DATA, rest) = packet.split_first()? else {
            return None;
        };
        let (number, body) = rest.split_first_chunk::<8>()?;
        let number = u64::from_le_bytes(*number);
        if !seen.is_new(number) {
            return None;
        }
        out.resize(body.len(), 0);
        let n = self.state.read_message(number, body, out).ok()?;
        out.truncate(n);
        seen.mark(number);
        Some(())
    }
}

/// Remembers which of the last 1024 packet numbers arrived.
#[derive(Default)]
pub struct Replay {
    /// One more than the highest number seen.
    next: u64,
    bits: [u64; 16],
}

impl Replay {
    const SIZE: u64 = 1024;

    fn at(number: u64) -> (usize, u64) {
        ((number / 64 % 16) as usize, 1 << (number % 64))
    }

    fn is_new(&self, number: u64) -> bool {
        let (word, bit) = Self::at(number);
        // u64::MAX is reserved by Noise, and `next` could not hold it.
        number != u64::MAX
            && (number >= self.next
                || (self.next - number <= Self::SIZE && self.bits[word] & bit == 0))
    }

    fn mark(&mut self, number: u64) {
        if number >= self.next {
            // Forget the numbers that fall out of the window.
            for n in self.next.max(number.saturating_sub(Self::SIZE - 1))..=number {
                let (word, bit) = Self::at(n);
                self.bits[word] &= !bit;
            }
            self.next = number + 1;
        }
        let (word, bit) = Self::at(number);
        self.bits[word] |= bit;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> (Session, Session) {
        let (mut hello, packet) = Hello::new(&[1; 32]).unwrap();
        let (phone, reply) = answer(&[1; 32], &packet).unwrap();
        assert!(!hello.accepts(&[WELCOME, 1, 2, 3]));
        assert!(
            hello.accepts(&reply),
            "a bad reply must not break the good one"
        );
        (hello.finish().unwrap(), phone)
    }

    #[test]
    fn only_the_right_key_gets_an_answer() {
        let (_, packet) = Hello::new(&[1; 32]).unwrap();
        assert!(answer(&[2; 32], &packet).is_none());
        assert!(answer(&[1; 32], &packet[..20]).is_none());
        assert!(answer(&[1; 32], &[]).is_none());
    }

    #[test]
    fn packets_open_once_and_only_unchanged() {
        let (pc, phone) = pair();
        let (mut packet, mut out, mut seen) = (vec![], vec![], Replay::default());
        pc.seal(b"hi", &mut packet);
        assert_eq!(packet.len(), 2 + OVERHEAD);
        for i in 0..packet.len() {
            let mut changed = packet.clone();
            changed[i] ^= 1;
            assert!(
                phone.open(&changed, &mut seen, &mut out).is_none(),
                "byte {i}"
            );
        }
        assert!(phone.open(&packet, &mut seen, &mut out).is_some());
        assert_eq!(out, b"hi");
        assert!(
            phone.open(&packet, &mut seen, &mut out).is_none(),
            "replayed"
        );
        assert!(
            pc.open(&packet, &mut Replay::default(), &mut out).is_none(),
            "sent back to its sender"
        );
    }

    #[test]
    fn replay_window_allows_reordering() {
        let mut seen = Replay::default();
        for n in [5, 3, 4, 2000, 1999, 977] {
            assert!(seen.is_new(n), "{n}");
            seen.mark(n);
            assert!(!seen.is_new(n), "{n}");
        }
        assert!(!seen.is_new(976), "too old");
        assert!(!seen.is_new(5));
        assert!(seen.is_new(1500));
        assert!(!seen.is_new(u64::MAX));
        seen.mark(u64::MAX - 1); // a huge jump must not hang
        assert!(!seen.is_new(1500));
    }
}
