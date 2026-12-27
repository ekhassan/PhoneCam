# PhoneCam

Turns an Android phone into a low-delay webcam for OBS on Windows, over Wi-Fi or a USB cable.
Free, open source, no account, no ads, and [no data collected](docs/PRIVACY.md).

**[Download the latest version](https://github.com/ekhassan/PhoneCam/releases/latest)**:
`PhoneCam-setup.exe` for Windows 10 and 11, `PhoneCam.apk` for Android 10 and later. What changed
is in [the changelog](CHANGELOG.md), measurements are in [the delay notes](docs/LATENCY.md).

The goal is 60 ms from real life to OBS. The one phone measured so far, a Galaxy A21s from 2020,
needs 84 to 92 ms, and 69 ms at 3x zoom.

## Use

1. Run `PhoneCam-setup.exe` on the PC. Windows may warn, because it isn't signed yet: press **More
   info**, then **Run anyway**. It installs the app, the OBS plugin and, on Windows 11, the
   webcam. Restart OBS if it was open.
2. Install and open PhoneCam on the phone. Tap **Pair with a PC** and point it at the code in the
   PC app. The first start also measures which camera mode is fastest, for less than a minute.
3. In OBS, add a **PhoneCam Live** source. For Zoom, Teams or a browser, press **OBS / Webcam** at
   the bottom right of the PC app, switch **Webcam** on and choose PhoneCam as the camera there.

Keep the phone app open while you use it. The phone and PC must be on the same network. For a
cable, turn on USB tethering on the phone and turn off mobile data, or Windows may use it. Video is
encrypted, and only paired devices connect.

The PC app changes the camera, resolution, zoom, brightness, focus, light, rotation, crop and
aspect ratio (16:9, 9:16, 1:1, 4:5, 4:3 or 21:9). It always shows the delay by the phone's own clock.
Press that number for the details and for **Test real delay**, which films the screen to measure all
of it; only that test can earn the "60 ms verified" badge. On the one phone
measured so far, zooming to 2x or 3x and moving the phone back lowers the delay by 11 to 16 ms.

In OBS, the properties of **PhoneCam Live** have the same camera settings: camera, resolution, zoom,
brightness, focus, light, aspect ratio, turn and mirror. A change in one place shows in the other,
and reaches the webcam too. The source can also keep the last picture when the phone disconnects.

On Windows 10, use OBS's Virtual Camera instead of the webcam.

Windows lets one program use a webcam at a time. To allow more on Windows 11 24H2 or later, open
Settings > Bluetooth & devices > Cameras > PhoneCam > Advanced camera options > Multi-app camera.

## Cable

Turn on USB tethering on the phone. PhoneCam then uses the cable even if Wi-Fi works too, and moves
over by itself if you plug it in later. The video goes straight from the phone to the PC and never
uses the internet; PhoneCam makes no internet connections at all.

Windows, however, sees a tethered phone as a way to the internet. PhoneCam offers to **block** that:
Windows then can't send anything through the phone's mobile data. It asks for permission once per
phone and stays in force, also without PhoneCam, until you switch off **Block the phone's internet**
in Settings. Do that before uninstalling if you use the phone's internet on this PC.

## Build

Needs Rust, LLVM, the Windows SDK, Inno Setup, the Android SDK with NDK 28.2, `cargo-ndk`, and
Linux or WSL for FFmpeg. In this order:

    wsl bash ffmpeg/build.sh
    powershell -ExecutionPolicy Bypass -File obs-plugin\build.ps1
    powershell -ExecutionPolicy Bypass -File installer\build.ps1
    cd android; .\gradlew assembleRelease

The installer appears in `target\installer`. For work on the PC app alone, `cargo build --release`
is enough. Test with `cargo test --release`.

GitHub builds and releases every push to `main`; see [Releasing](docs/RELEASING.md).

## Licences

Apache-2.0, except the OBS plugin (GPL-2.0-or-later, because it links to OBS). FFmpeg is used as
separate DLLs under LGPL-2.1-or-later. The font is a cut-down, renamed Mona Sans under the
[SIL Open Font License](desktop/fonts/OFL.txt). The Rust packages inside are listed in
[LICENSE-third-party.txt](installer/LICENSE-third-party.txt); after changing `Cargo.lock`, run
`python installer/licences.py`.

How both apps should look is in [the design system](design/design-system.html); open it in a browser.
