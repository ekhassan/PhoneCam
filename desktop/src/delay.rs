//! Measures real delay: from light leaving the monitor to a frame arriving on this PC. A code
//! that changes with every screen refresh is filmed and read back from the video.

use crate::gpu::Reader;
use crate::share::{NAME, Share};
use crate::stats::{percentile, qpc_per_ms};
use crate::{Res, timecode};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::WaitForSingleObject;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, w};

/// Size of the pictures a `Source` delivers.
pub const GRAB_W: usize = 640;
pub const GRAB_H: usize = 360;
const TITLE: &str = "PhoneCam delay test";
/// The window when it isn't full screen, in the screen's top-left corner.
pub const SMALL: (i32, i32) = (440, 320);

fn report(what: &str, ms: &mut [f64]) -> String {
    if ms.is_empty() {
        return format!("{what}: nothing measured");
    }
    let count = ms.len();
    let mut at = |p| percentile(ms, p).unwrap_or_default();
    format!(
        "{what}: median {:.1} ms, 95th percentile {:.1} ms, worst {:.1} ms, best {:.1} ms ({} samples)",
        at(0.5),
        at(0.95),
        at(1.0),
        at(0.0),
        count
    )
}

/// When each code (numbered by DXGI's present count) reached the monitor, in QPC ticks.
type Shown = BTreeMap<u32, i64>;

/// Delay of one webcam frame: from its code appearing to the frame arriving.
fn delay_ms(shown: &Shown, code: u32, arrived: i64, per_ms: f64) -> Option<f64> {
    shown
        .iter()
        .rev()
        .find(|&(&id, &at)| id % timecode::MODULUS == code && at <= arrived)
        .map(|(_, &at)| (arrived - at) as f64 / per_ms)
}

/// Fills in the next frame as gray pixels and returns when it arrived. An error ends the test.
pub type Source = Box<dyn FnMut(&mut [u8]) -> Res<i64>>;

/// Reads PhoneCam's shared pictures; a frame "arrives" when the OBS plugin first draws it.
pub fn our_video() -> Res<Source> {
    let share = Share::open(NAME)?;
    let mut last = share.latest.load(Relaxed);
    let mut opened: Option<(i64, Reader)> = None;
    Ok(Box::new(move |out| {
        let start = Instant::now();
        loop {
            if start.elapsed() > Duration::from_secs(5) {
                return Err(
                    "no frames in OBS: is PhoneCam connected and its source visible?".into(),
                );
            }
            let id = share.latest.load(Acquire);
            if id == 0 || id == last {
                std::thread::sleep(Duration::from_millis(1));
                continue;
            }
            last = id;
            if opened.as_ref().is_none_or(|o| o.0 != id >> 32) {
                opened = Some((id >> 32, Reader::open(&share)?));
            }
            // Copied at once: its texture is reused three frames later.
            shrink(opened.as_mut().unwrap().1.read(id)?, out);
            // Drawn within a few OBS frames, or skipped for a newer one.
            for _ in 0..60 {
                match share.times(id) {
                    Some(t) if t.drawn != 0 => return Ok(t.drawn),
                    Some(_) => std::thread::sleep(Duration::from_millis(1)),
                    None => break,
                }
            }
        }
    }))
}

/// Averages the green channel down to the size the pattern reader wants.
fn shrink((w, h, pixels): (usize, usize, Vec<u8>), out: &mut [u8]) {
    for (i, gray) in out.iter_mut().enumerate() {
        let (x, y) = (i % GRAB_W, i / GRAB_W);
        let xs = x * w / GRAB_W..((x + 1) * w / GRAB_W).max(x * w / GRAB_W + 1);
        let ys = y * h / GRAB_H..((y + 1) * h / GRAB_H).max(y * h / GRAB_H + 1);
        let count = (xs.len() * ys.len()) as u32;
        let sum: u32 = ys
            .flat_map(|y| xs.clone().map(move |x| (x, y)))
            .map(|(x, y)| pixels[(y * w + x) * 4 + 1] as u32)
            .sum();
        *gray = (sum / count) as u8;
    }
}

/// Shows the pattern and measures until the time is up or the user presses Esc. Returns the
/// median and the 95th percentile in milliseconds; `log` gets readable progress lines.
pub fn measure(
    name: &str,
    mut source: Source,
    seconds: u64,
    fullscreen: bool,
    log: impl Fn(String),
) -> Res<(f64, f64)> {
    let shown = Arc::new(Mutex::new(Shown::new()));
    let stop = Arc::new(AtomicBool::new(false));
    let window = {
        let (shown, stop) = (shown.clone(), stop.clone());
        std::thread::spawn(move || {
            let result = show_codes(&shown, &stop, fullscreen).map_err(|e| e.to_string());
            stop.store(true, Relaxed);
            result
        })
    };
    std::thread::sleep(Duration::from_millis(500));

    log(format!(
        "Testing {name} for {seconds} s. Point the phone at the pattern; Esc stops."
    ));
    let per_ms = qpc_per_ms();
    let mut frame = vec![0; GRAB_W * GRAB_H];
    let (mut delays, mut frames, mut second) = (vec![], 0, vec![]);
    let mut started: Option<Instant> = None;
    let mut last_line = Instant::now();
    let mut failure = None;
    while !stop.load(Relaxed) {
        let arrived = match source(&mut frame) {
            Ok(arrived) => arrived,
            Err(e) => {
                failure = Some(e);
                break;
            }
        };
        let start = *started.get_or_insert_with(Instant::now);
        if start.elapsed() < Duration::from_secs(1) {
            continue; // the webcam is still settling
        }
        frames += 1;
        if let Some(code) = timecode::read(&frame, GRAB_W, GRAB_H)
            && let Some(ms) = delay_ms(&shown.lock().unwrap(), code, arrived, per_ms)
        {
            delays.push(ms);
            second.push(ms);
        }
        if last_line.elapsed() >= Duration::from_secs(1) {
            last_line = Instant::now();
            log(format!("  {}", report("last second", &mut second)));
            second.clear();
        }
        if start.elapsed() >= Duration::from_secs(seconds + 1) {
            break;
        }
    }
    stop.store(true, Relaxed);
    drop(source);
    window.join().map_err(|_| "the window crashed")??;
    {
        let shown = shown.lock().unwrap();
        if let (Some((a, start)), Some((b, end))) =
            (shown.first_key_value(), shown.last_key_value())
            && a != b
        {
            let hz = (b - a) as f64 / ((end - start) as f64 / per_ms / 1000.0);
            log(format!(
                "Showed {} timed codes at {hz:.1} per second.",
                shown.len()
            ));
        }
    }
    log(format!(
        "Read the pattern in {} of {frames} frames.",
        delays.len()
    ));
    if let Some(e) = failure {
        return Err(e);
    }
    // Ordinary scenes look like a code now and then, so a few readings prove nothing.
    if delays.len() * 2 < frames || delays.is_empty() {
        return Err("too few frames showed the pattern: keep its white frame fully in view".into());
    }
    log(report(name, &mut delays));
    let mut at = |p| percentile(&mut delays, p).unwrap_or_default();
    Ok((at(0.5), at(0.95)))
}

extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_KEYDOWN if wp.0 == 0x1B => {
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

/// Shows a new code on every screen refresh and records when each one became visible.
fn show_codes(shown: &Mutex<Shown>, stop: &AtomicBool, fullscreen: bool) -> Res<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: w!("PhoneCamBench"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        // The self-test window stays small and never takes keyboard focus.
        let (x, y, width, height, ex) = if fullscreen {
            (0, 0, sw, sh, WS_EX_TOPMOST)
        } else {
            (
                0,
                0,
                SMALL.0,
                SMALL.1,
                WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            )
        };
        let title: Vec<u16> = TITLE.encode_utf16().chain([0]).collect();
        let hwnd = CreateWindowExW(
            ex,
            w!("PhoneCamBench"),
            windows::core::PCWSTR(title.as_ptr()),
            WS_POPUP,
            x,
            y,
            width,
            height,
            None,
            None,
            Some(instance),
            None,
        )?;
        let _ = ShowWindow(
            hwnd,
            if fullscreen {
                SW_SHOW
            } else {
                SW_SHOWNOACTIVATE
            },
        );

        let mut device = None;
        let mut context = None;
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_FLAG(0),
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )?;
        let device: ID3D11Device = device.ok_or("no D3D11 device")?;
        let context: ID3D11DeviceContext1 = context.ok_or("no D3D11 context")?.cast()?;
        let factory: IDXGIFactory2 = device.cast::<IDXGIDevice>()?.GetAdapter()?.GetParent()?;
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            Flags: DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT.0 as u32,
            ..Default::default()
        };
        let chain: IDXGISwapChain2 = factory
            .CreateSwapChainForHwnd(&device, hwnd, &desc, None, None)?
            .cast()?;
        chain.SetMaximumFrameLatency(1)?;
        let ready = chain.GetFrameLatencyWaitableObject();
        let output = chain.GetContainingOutput()?;

        let cell = (width / timecode::WIDTH as i32).min(height / timecode::HEIGHT as i32);
        let left = (width - cell * timecode::WIDTH as i32) / 2;
        let top = (height - cell * timecode::HEIGHT as i32) / 2;
        // The monitor draws top to bottom: the code's middle lights up this far into a refresh.
        let depth = (y + height / 2) as f64 / sh as f64;
        let mut refresh = Refresh::default();

        while !stop.load(Relaxed) {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    return Ok(());
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            WaitForSingleObject(ready, 100);
            // One code per refresh, even when the graphics driver forces vertical sync off.
            output.WaitForVBlank()?;

            let id = chain.GetLastPresentCount()? + 1;
            let buffer: ID3D11Texture2D = chain.GetBuffer(0)?;
            let mut view = None;
            device.CreateRenderTargetView(&buffer, None, Some(&mut view))?;
            let view: ID3D11RenderTargetView = view.ok_or("no render target")?;
            context.ClearRenderTargetView(&view, &[0.0, 0.0, 0.0, 1.0]);
            let rects: Vec<RECT> = timecode::white_rects(id)
                .into_iter()
                .map(|(cx, cy, cw, ch)| RECT {
                    left: left + cx as i32 * cell,
                    top: top + cy as i32 * cell,
                    right: left + (cx + cw) as i32 * cell,
                    bottom: top + (cy + ch) as i32 * cell,
                })
                .collect();
            context.ClearView(&view, &[1.0, 1.0, 1.0, 1.0], Some(&rects));
            chain.Present(1, DXGI_PRESENT(0)).ok()?;

            let mut stats = DXGI_FRAME_STATISTICS::default();
            if chain.GetFrameStatistics(&mut stats).is_ok()
                && stats.SyncQPCTime != 0
                && let Some(period) = refresh.period(&stats)
            {
                let late = stats
                    .SyncRefreshCount
                    .wrapping_sub(stats.PresentRefreshCount) as f64;
                let at = stats.SyncQPCTime as f64 + (depth - late) * period;
                shown
                    .lock()
                    .unwrap()
                    .entry(stats.PresentCount)
                    .or_insert(at as i64);
            }
        }
        let _ = DestroyWindow(hwnd);
        Ok(())
    }
}

/// The real refresh period in QPC ticks, from the monitor's own refresh counter.
#[derive(Default)]
struct Refresh {
    first: Option<(u32, i64)>,
}

impl Refresh {
    fn period(&mut self, s: &DXGI_FRAME_STATISTICS) -> Option<f64> {
        let (count, at) = *self
            .first
            .get_or_insert((s.SyncRefreshCount, s.SyncQPCTime));
        let refreshes = s.SyncRefreshCount.wrapping_sub(count);
        (refreshes >= 10).then(|| (s.SyncQPCTime - at) as f64 / refreshes as f64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delay_uses_the_newest_matching_code_already_on_screen() {
        let m = timecode::MODULUS;
        let shown = Shown::from([(5, 1000), (6, 2000), (5 + m, 9000), (5 + 2 * m, 20_000)]);
        assert_eq!(delay_ms(&shown, 5, 9500, 10.0), Some(50.0));
        assert_eq!(delay_ms(&shown, 6, 2300, 10.0), Some(30.0));
        assert_eq!(delay_ms(&shown, 7, 9500, 10.0), None);
    }

    #[test]
    fn report_gives_percentiles() {
        let mut ms: Vec<f64> = (0..=100).rev().map(f64::from).collect();
        let text = report("x", &mut ms);
        assert!(
            text.contains("median 50.0") && text.contains("percentile 95.0"),
            "{text}"
        );
    }
}
