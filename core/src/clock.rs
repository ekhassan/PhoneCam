//! Turns times on the phone's clock into times on the PC's clock.

use std::collections::VecDeque;

/// Pings kept; at five a second this covers about six seconds, so clock drift stays tiny.
const KEEP: usize = 32;

#[derive(Default)]
pub struct Clock {
    /// Round trip and offset (phone minus PC) of recent pings, in microseconds.
    pings: VecDeque<(i64, i64)>,
}

impl Clock {
    pub fn add(&mut self, sent_us: i64, phone_us: i64, back_us: i64) {
        let trip = back_us.saturating_sub(sent_us);
        if trip < 0 {
            return;
        }
        if self.pings.len() == KEEP {
            self.pings.pop_front();
        }
        self.pings
            .push_back((trip, phone_us.wrapping_sub(sent_us + trip / 2)));
    }

    /// The fastest round trip has the least room for error.
    fn best(&self) -> Option<(i64, i64)> {
        self.pings.iter().copied().min_by_key(|p| p.0)
    }

    pub fn round_trip_us(&self) -> Option<i64> {
        self.best().map(|p| p.0)
    }

    pub fn to_pc(&self, phone_us: i64) -> Option<i64> {
        self.best().map(|p| phone_us.wrapping_sub(p.1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_the_fastest_ping() {
        let mut clock = Clock::default();
        assert_eq!(clock.to_pc(0), None);
        // The phone is 1,000,000 us ahead. The slow ping lost 40 ms one way only.
        clock.add(100, 1_040_100, 41_100);
        clock.add(50_000, 1_051_000, 52_000);
        clock.add(9, 5, 1); // impossible: came back before it was sent
        assert_eq!(clock.round_trip_us(), Some(2000));
        assert_eq!(clock.to_pc(1_060_000), Some(60_000));
        for _ in 0..KEEP {
            clock.add(0, 500, 1000); // old pings are forgotten
        }
        assert_eq!(clock.to_pc(60), Some(60));
    }
}
