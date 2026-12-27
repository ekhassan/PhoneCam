//! Time in QueryPerformanceCounter ticks, and percentiles.

use std::sync::OnceLock;
use windows::Win32::System::Performance::*;

pub fn qpc() -> i64 {
    let mut t = 0;
    unsafe {
        let _ = QueryPerformanceCounter(&mut t);
    }
    t
}

pub fn qpc_per_ms() -> f64 {
    static PER_MS: OnceLock<f64> = OnceLock::new();
    *PER_MS.get_or_init(|| {
        let mut f = 0;
        unsafe {
            let _ = QueryPerformanceFrequency(&mut f);
        }
        f as f64 / 1000.0
    })
}

/// The value below which a share `p` of the samples lies. Sorts them.
pub fn percentile(ms: &mut [f64], p: f64) -> Option<f64> {
    ms.sort_by(f64::total_cmp);
    ms.get(((ms.len().max(1) - 1) as f64 * p).round() as usize)
        .copied()
}
