//! The messages inside encrypted packets.

/// Video bytes per packet; keeps a whole datagram under the usual 1500-byte limit.
pub const PART: usize = 1300;
/// Largest frame accepted: 2048 parts, about 2.6 MB.
pub const MAX_PARTS: u16 = 2048;
/// Room for any message.
pub const MAX_MESSAGE: usize = PART + 22;
/// Most part numbers one `Ask` can hold; more are asked for as a whole frame.
const MAX_ASK: usize = 256;

#[derive(Debug, Clone, PartialEq)]
pub enum Message<'a> {
    /// PC to phone, with the PC's clock.
    Ping {
        sent_us: i64,
    },
    /// The phone's answer, with both clocks.
    Pong {
        sent_us: i64,
        phone_us: i64,
    },
    /// One piece of an encoded frame.
    Part(Part<'a>),
    /// PC to phone: send these parts again. An empty list means the whole frame.
    Ask {
        frame: u32,
        parts: Vec<u16>,
    },
    /// PC to phone: the picture is broken until a new keyframe comes.
    Keyframe,
    Bye,
    /// PC to phone: the wanted camera settings. Phone to PC: what its cameras can do. Both are
    /// `name=value` lines that the core doesn't read, sent again and again, so losing one is fine.
    State(&'a [u8]),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Part<'a> {
    pub frame: u32,
    pub index: u16,
    pub count: u16,
    pub key: bool,
    pub hevc: bool,
    /// Start of the frame's exposure on the phone's clock.
    pub captured_us: i64,
    /// How old the frame was when it left the phone.
    pub age_us: u32,
    pub data: &'a [u8],
}

impl<'a> Message<'a> {
    pub fn write(&self, out: &mut Vec<u8>) {
        out.clear();
        match self {
            Message::Ping { sent_us } => {
                out.push(0);
                out.extend(sent_us.to_le_bytes());
            }
            Message::Pong { sent_us, phone_us } => {
                out.push(1);
                out.extend(sent_us.to_le_bytes());
                out.extend(phone_us.to_le_bytes());
            }
            Message::Part(p) => {
                out.push(2);
                out.extend(p.frame.to_le_bytes());
                out.extend(p.index.to_le_bytes());
                out.extend(p.count.to_le_bytes());
                out.push(p.key as u8 | (p.hevc as u8) << 1);
                out.extend(p.captured_us.to_le_bytes());
                out.extend(p.age_us.to_le_bytes());
                out.extend(p.data);
            }
            Message::Ask { frame, parts } => {
                out.push(3);
                out.extend(frame.to_le_bytes());
                if parts.len() <= MAX_ASK {
                    parts.iter().for_each(|p| out.extend(p.to_le_bytes()));
                }
            }
            Message::Keyframe => out.push(4),
            Message::Bye => out.push(5),
            Message::State(text) => {
                out.push(6);
                out.extend(*text);
            }
        }
    }

    pub fn read(bytes: &'a [u8]) -> Option<Self> {
        let (&kind, rest) = bytes.split_first()?;
        let mut r = Reader(rest);
        Some(match kind {
            0 => Message::Ping {
                sent_us: i64::from_le_bytes(r.take()?),
            },
            1 => Message::Pong {
                sent_us: i64::from_le_bytes(r.take()?),
                phone_us: i64::from_le_bytes(r.take()?),
            },
            2 => {
                let frame = u32::from_le_bytes(r.take()?);
                let index = u16::from_le_bytes(r.take()?);
                let count = u16::from_le_bytes(r.take()?);
                let [flags] = r.take()?;
                let captured_us = i64::from_le_bytes(r.take()?);
                let age_us = u32::from_le_bytes(r.take()?);
                let data = r.0;
                // Every part is full except the last one.
                let full = index + 1 < count;
                if index >= count
                    || count > MAX_PARTS
                    || data.is_empty()
                    || data.len() > PART
                    || (full && data.len() != PART)
                {
                    return None;
                }
                Message::Part(Part {
                    frame,
                    index,
                    count,
                    key: flags & 1 != 0,
                    hevc: flags & 2 != 0,
                    captured_us,
                    age_us,
                    data,
                })
            }
            3 => Message::Ask {
                frame: u32::from_le_bytes(r.take()?),
                parts: r
                    .0
                    .as_chunks()
                    .0
                    .iter()
                    .map(|c| u16::from_le_bytes(*c))
                    .collect(),
            },
            4 => Message::Keyframe,
            5 => Message::Bye,
            6 => Message::State(r.0),
            _ => return None,
        })
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, tail) = self.0.split_first_chunk::<N>()?;
        self.0 = tail;
        Some(*head)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_survive_a_round_trip() {
        let data = [7u8; PART];
        let part = Part {
            frame: 9,
            index: 1,
            count: 3,
            key: true,
            hevc: false,
            captured_us: -5,
            age_us: 70_000,
            data: &data,
        };
        let mut out = vec![];
        for m in [
            Message::Ping { sent_us: 1 },
            Message::Pong {
                sent_us: 1,
                phone_us: i64::MIN,
            },
            Message::Part(part),
            Message::Ask {
                frame: 4,
                parts: vec![0, 700],
            },
            Message::Keyframe,
            Message::Bye,
            Message::State(b"torch=1"),
        ] {
            m.write(&mut out);
            assert!(out.len() <= MAX_MESSAGE);
            assert_eq!(Message::read(&out), Some(m));
        }
    }

    #[test]
    fn broken_messages_are_refused() {
        let data = [7u8; PART];
        let good = Part {
            frame: 9,
            index: 1,
            count: 2,
            key: false,
            hevc: false,
            captured_us: 0,
            age_us: 0,
            data: &data[..10],
        };
        let refused = |p: Part| {
            let mut out = vec![];
            Message::Part(p).write(&mut out);
            Message::read(&out).is_none()
        };
        assert!(!refused(good));
        assert!(refused(Part { index: 2, ..good }));
        assert!(refused(Part { index: 0, ..good }), "short middle part");
        assert!(refused(Part {
            count: MAX_PARTS + 1,
            ..good
        }));
        assert!(refused(Part { data: &[], ..good }));
        assert!(Message::read(&[]).is_none());
        assert!(Message::read(&[0, 1, 2]).is_none());
        assert!(Message::read(&[99]).is_none());
    }
}
