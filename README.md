# PhoneCam

Turns an Android phone into a low-delay webcam for OBS on Windows, over Wi-Fi or a USB cable.
Free, open source, no account, no ads. Work in progress: see [the plan](docs/PLAN.md) and
[the delay measurements](docs/LATENCY.md).

## Use

1. Run `PhoneCam-setup.exe` on the PC. It installs the app, the OBS plugin and, on Windows 11, the
   webcam. Restart OBS if it was open.
2. Install and open PhoneCam on the phone. Tap **Pair with a PC** and point it at the code in the
   PC app. The first start also measures which camera mode is fastest, for less than a minute.
3. In OBS, add a **PhoneCam Live** source. For Zoom, Teams or a browser, tick **Webcam** in the PC
   app and choose PhoneCam as the camera there.

Keep the phone app open while you use it. The phone and PC must be on the same network. For a
cable, turn on USB tethering on the phone and turn off mobile data, or Windows may use it. Video is
encrypted, and only paired devices connect.

The PC app changes the camera, resolution, zoom, brightness, focus, light, rotation, crop and
aspect ratio (16:9, 9:16, 1:1, 4:5, 4:3 or 21:9). It always shows the delay by the phone's own clock; **Test real delay** films the screen to measure
all of it, and only that test can earn the "60 ms verified" badge. On the one phone
measured so far, zooming to 2x or 3x and moving the phone back lowers the delay by 11 to 16 ms.

On Windows 10, use OBS's Virtual Camera instead of the webcam.

Windows lets one program use a webcam at a time. To allow more on Windows 11 24H2 or later, open
Settings > Bluetooth & devices > Cameras > PhoneCam > Advanced camera options > Multi-app camera.

## Cable

Turn on USB tethering on the phone. PhoneCam then uses the cable even if Wi-Fi works too, and moves
over by itself if you plug it in later. The video goes straight from the phone to the PC and never
uses the internet; PhoneCam makes no internet connections at all.

Windows, however, sees a tethered phone as a way to the internet. PhoneCam offers to **block** that:
Windows then can't send anything through the phone's mobile data. It asks for permission once per
phone and stays in force, also without PhoneCam, until you press **Allow its internet again**. Do
that before uninstalling if you use the phone's internet on this PC.

## Build

Needs Rust, LLVM, the Windows SDK, Inno Setup, the Android SDK with NDK 28.2, `cargo-ndk`, and
Linux or WSL for FFmpeg. In this order:

    wsl bash ffmpeg/build.sh
    powershell -ExecutionPolicy Bypass -File obs-plugin\build.ps1
    powershell -ExecutionPolicy Bypass -File installer\build.ps1
    cd android; .\gradlew assembleRelease

The installer appears in `target\installer`. For work on the PC app alone, `cargo build --release`
is enough. Test with `cargo test --release`.

## Licences

Apache-2.0, except the OBS plugin (GPL-2.0-or-later, because it links to OBS). FFmpeg is used as
separate DLLs under LGPL-2.1-or-later.
