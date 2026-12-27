//! What the phone and the PC share: encrypted packets, frame reassembly and clock sync.

pub mod clock;
pub mod crypto;
#[cfg(target_os = "android")]
mod jni;
pub mod packet;
pub mod pc;
pub mod phone;
pub mod reassembly;

use std::sync::OnceLock;
use std::time::Instant;

/// UDP port the phone listens on.
pub const PORT: u16 = 47800;

/// This device's own clock, in microseconds. Never goes back.
pub fn now_us() -> i64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_micros() as i64
}
