//! PhoneCam for Windows: receives the phone's video and shares it with OBS and other programs.
#![windows_subsystem = "windows"]

use phonecam_desktop::ui;
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
use windows::Win32::Media::timeBeginPeriod;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, w};

fn main() {
    unsafe {
        // Two copies would fight over the phone and the shared picture.
        let _only = CreateMutexW(None, false, w!("Local\\PhoneCam.App"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(window) = FindWindowW(&HSTRING::from(ui::CLASS), None) {
                let _ = ShowWindow(window, SW_RESTORE);
                let _ = SetForegroundWindow(window);
            }
            return;
        }
        // Short waits would otherwise last up to 16 ms.
        timeBeginPeriod(1);
        // Windows 11 ignores that, and saves power, once the window is minimised or covered.
        let full = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED
                | PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION,
            StateMask: 0,
        };
        let size = size_of_val(&full) as u32;
        let to = (&raw const full).cast();
        let _ = SetProcessInformation(GetCurrentProcess(), ProcessPowerThrottling, to, size);
        if let Err(e) = ui::run() {
            let text = HSTRING::from(format!("PhoneCam has to close: {e}"));
            MessageBoxW(None, &text, &HSTRING::from(ui::TITLE), MB_ICONERROR);
        }
    }
}
