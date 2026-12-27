//! Puts frames back together. Asks for lost parts while there is time, then gives up on the
//! frame and waits for a keyframe, so a bad network costs frames and never adds delay.

use crate::packet::{PART, Part};
use std::collections::BTreeMap;

/// Parts missing this long after the frame's last packet are treated as lost.
const QUIET_US: i64 = 5_000;
/// The answer to a request can get lost too, so it is repeated after this long.
const ASK_AGAIN_US: i64 = 12_000;
/// A frame that holds up newer ones for this long is dropped.
const GIVE_UP_US: i64 = 50_000;
/// A keyframe request can get lost too, so it is repeated.
const REPEAT_US: i64 = 250_000;
/// Frames further ahead than this mean the stream jumped, for example after a long dropout.
const AHEAD: u32 = 64;

#[derive(Debug, PartialEq)]
pub struct Frame {
    pub id: u32,
    pub key: bool,
    pub hevc: bool,
    /// Phone clock.
    pub captured_us: i64,
    /// How old the frame was when it left the phone.
    pub age_us: u32,
    pub data: Vec<u8>,
}

#[derive(Debug, PartialEq)]
pub enum Request {
    Parts { frame: u32, parts: Vec<u16> },
    Keyframe,
}

struct Partial {
    frame: Frame,
    have: Vec<bool>,
    left: usize,
    last_us: i64,
    asked: Option<i64>,
}

#[derive(Default)]
pub struct Reassembler {
    /// The next frame the decoder needs. `None` means only a keyframe will do.
    next: Option<u32>,
    /// Everything below this was delivered or dropped.
    floor: u32,
    partial: BTreeMap<u32, Partial>,
    /// Since when `next` has been late: something newer has already arrived.
    late_since: Option<i64>,
    /// A frame of which nothing arrived, and when it was asked for.
    asked_whole: Option<(u32, i64)>,
    asked_key: Option<i64>,
    pub dropped: u64,
}

impl Reassembler {
    pub fn push(&mut self, p: &Part, now: i64) {
        if p.frame < self.floor {
            return;
        }
        if p.frame - self.floor > AHEAD {
            self.wait_for_key(p.frame);
        }
        let entry = self.partial.entry(p.frame).or_insert_with(|| Partial {
            frame: Frame {
                id: p.frame,
                key: p.key,
                hevc: p.hevc,
                captured_us: p.captured_us,
                age_us: p.age_us,
                data: vec![0; p.count as usize * PART],
            },
            have: vec![false; p.count as usize],
            left: p.count as usize,
            last_us: now,
            asked: None,
        });
        let i = p.index as usize;
        if entry.have.len() != p.count as usize || entry.have[i] {
            return;
        }
        entry.have[i] = true;
        entry.left -= 1;
        entry.last_us = now;
        entry.frame.data[i * PART..][..p.data.len()].copy_from_slice(p.data);
        if i + 1 == entry.have.len() {
            entry.frame.data.truncate(i * PART + p.data.len());
        }
    }

    /// The next frame that can be decoded now. A finished keyframe skips everything older.
    pub fn pop(&mut self) -> Option<Frame> {
        let ready = |(&id, p): (&u32, &Partial)| (p.left == 0).then_some(id);
        let id = self
            .partial
            .iter()
            .rev()
            .filter(|(_, p)| p.frame.key)
            .find_map(ready)
            .or_else(|| self.partial.get_key_value(&self.next?).and_then(ready))?;
        let newer = self.partial.split_off(&id.saturating_add(1));
        let frame = std::mem::replace(&mut self.partial, newer).remove(&id)?;
        self.dropped += self.next.map_or(0, |next| (id - next) as u64);
        self.floor = id.saturating_add(1);
        self.next = Some(self.floor);
        self.late_since = None;
        self.asked_key = None;
        Some(frame.frame)
    }

    /// True while something is missing, so the caller should check again soon.
    pub fn busy(&self) -> bool {
        !self.partial.is_empty()
    }

    /// What to ask the phone for. Call after every packet and while `busy`.
    pub fn requests(&mut self, now: i64) -> Vec<Request> {
        let mut out = vec![];
        if let Some(next) = self.next {
            let newest = self.partial.keys().next_back().copied();
            match newest {
                Some(newest) if newest > next => {
                    let since = *self.late_since.get_or_insert(now);
                    if now - since > GIVE_UP_US {
                        self.wait_for_key(newest);
                    } else if !self.partial.contains_key(&next)
                        && self
                            .asked_whole
                            .is_none_or(|(id, at)| id != next || now - at > ASK_AGAIN_US)
                    {
                        self.asked_whole = Some((next, now));
                        out.push(Request::Parts {
                            frame: next,
                            parts: vec![],
                        });
                    }
                }
                // Nothing newer yet, but this frame itself has stalled.
                Some(newest) if now - self.partial[&newest].last_us > GIVE_UP_US => {
                    self.wait_for_key(newest);
                }
                _ => {}
            }
        }
        let newest = self.partial.keys().next_back().copied();
        for (&id, p) in &mut self.partial {
            let lost = Some(id) != newest || now - p.last_us > QUIET_US;
            // While waiting for a keyframe, other frames are useless.
            if p.left > 0
                && p.asked.is_none_or(|at| now - at > ASK_AGAIN_US)
                && lost
                && (self.next.is_some() || p.frame.key)
            {
                p.asked = Some(now);
                out.push(Request::Parts {
                    frame: id,
                    parts: (0..).zip(&p.have).filter(|h| !h.1).map(|h| h.0).collect(),
                });
            }
        }
        if self.next.is_none() && self.asked_key.is_none_or(|at| now - at > REPEAT_US) {
            self.asked_key = Some(now);
            out.push(Request::Keyframe);
        }
        out
    }

    /// The decoder failed: nothing is usable until a new keyframe.
    pub fn reset(&mut self) {
        self.wait_for_key(self.floor);
    }

    fn wait_for_key(&mut self, newest: u32) {
        if let Some(next) = self.next.take() {
            self.dropped += (newest - next) as u64;
        }
        self.floor = self.floor.max(newest.saturating_sub(AHEAD / 2));
        self.partial = self.partial.split_off(&self.floor);
        self.partial.retain(|_, p| p.frame.key);
        self.late_since = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAST: [u8; 10] = [9; 10];

    fn part(frame: u32, index: u16, count: u16, key: bool) -> Part<'static> {
        static FULL: [u8; PART] = [1; PART];
        Part {
            frame,
            index,
            count,
            key,
            hevc: false,
            captured_us: frame as i64,
            age_us: 0,
            data: if index + 1 == count { &LAST } else { &FULL },
        }
    }

    fn started() -> Reassembler {
        let mut r = Reassembler::default();
        r.push(&part(0, 0, 1, true), 0);
        assert_eq!(r.pop().unwrap().id, 0);
        r
    }

    #[test]
    fn joins_parts_in_any_order() {
        let mut r = started();
        for i in [2, 0, 0, 1] {
            assert!(r.pop().is_none());
            r.push(&part(1, i, 3, false), 0);
        }
        let f = r.pop().unwrap();
        assert_eq!(f.data.len(), 2 * PART + 10);
        assert_eq!(f.data[2 * PART..], LAST);
        assert!(r.requests(100).is_empty());
    }

    #[test]
    fn starts_only_with_a_keyframe() {
        let mut r = Reassembler::default();
        r.push(&part(40, 0, 1, false), 0);
        assert!(r.pop().is_none());
        assert_eq!(r.requests(0), [Request::Keyframe]);
        assert!(r.requests(1000).is_empty(), "not again right away");
        assert_eq!(r.requests(REPEAT_US + 1), [Request::Keyframe]);
        r.push(&part(41, 0, 1, true), 0);
        assert_eq!(r.pop().unwrap().id, 41);
        assert_eq!(r.dropped, 0);
    }

    #[test]
    fn asks_for_lost_parts_and_keeps_the_order() {
        let mut r = started();
        r.push(&part(1, 0, 3, false), 0);
        assert!(r.requests(1000).is_empty(), "may still be on its way");
        let ask = Request::Parts {
            frame: 1,
            parts: vec![1, 2],
        };
        assert_eq!(r.requests(QUIET_US + 1), [ask]);
        r.push(&part(2, 0, 1, false), 10_000);
        assert!(r.pop().is_none(), "frame 2 needs frame 1");
        assert!(r.requests(10_000).is_empty(), "not again right away");
        r.push(&part(1, 1, 3, false), 12_000);
        r.push(&part(1, 2, 3, false), 12_000);
        assert_eq!(r.pop().unwrap().id, 1);
        assert_eq!(r.pop().unwrap().id, 2);
        assert_eq!(r.dropped, 0);
    }

    #[test]
    fn asks_for_a_frame_lost_whole_then_gives_up() {
        let mut r = started();
        r.push(&part(2, 0, 1, false), 0);
        let whole = Request::Parts {
            frame: 1,
            parts: vec![],
        };
        assert_eq!(r.requests(0), [whole]);
        assert!(r.requests(ASK_AGAIN_US).is_empty());
        assert_eq!(
            r.requests(ASK_AGAIN_US + 1).len(),
            1,
            "the answer may be lost too"
        );
        assert_eq!(r.requests(GIVE_UP_US + 1), [Request::Keyframe]);
        r.push(&part(3, 0, 1, false), GIVE_UP_US);
        assert!(r.pop().is_none());
        r.push(&part(4, 0, 1, true), GIVE_UP_US);
        r.push(&part(5, 0, 1, false), GIVE_UP_US);
        assert_eq!(r.pop().unwrap().id, 4);
        assert_eq!(r.pop().unwrap().id, 5);
        r.push(&part(1, 0, 1, false), GIVE_UP_US);
        assert!(!r.busy(), "too late to matter");
    }

    #[test]
    fn a_long_dropout_or_restart_recovers() {
        let mut r = started();
        r.push(&part(5000, 0, 1, false), 0);
        assert!(r.pop().is_none());
        assert_eq!(r.requests(0), [Request::Keyframe]);
        r.push(&part(5001, 0, 1, true), 0);
        assert_eq!(r.pop().unwrap().id, 5001);
        r.push(&part(u32::MAX, 0, 2, false), 0); // must not overflow
        r.requests(1);
    }

    #[test]
    fn a_stalled_last_frame_is_dropped() {
        let mut r = started();
        r.push(&part(1, 0, 2, false), 0);
        r.requests(QUIET_US + 1);
        assert_eq!(r.requests(GIVE_UP_US + 1), [Request::Keyframe]);
    }
}
