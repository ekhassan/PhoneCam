# PhoneCam

Turns an Android phone into a low-delay webcam for OBS on Windows, over Wi-Fi or a USB cable.
Free, open source, no account, no ads, and [no data collected](docs/PRIVACY.md).

**[Download the latest version](https://github.com/ekhassan/PhoneCam/releases/latest)**:
`PhoneCam-setup.exe` for Windows 10 and 11, `PhoneCam.apk` for Android 10 and later. What changed
is in [the changelog](CHANGELOG.md), measurements are in [the delay notes](docs/LATENCY.md).

The one phone measured so far, a Galaxy A21s from 2020, needs 84 to 92 ms from real life to OBS, and
69 ms at 3x zoom.

## Use

1. Run `PhoneCam-setup.exe` on the PC and restart OBS if it was open.
2. Open PhoneCam on the phone, tap **Scan the code** and point it at the code in the PC app.
   Or tap **Use a cable** and pair without a code.
3. In OBS, add a **PhoneCam Live** source.

[The guide](site/src/pages/guide.md) has the rest: Zoom, Teams and browsers, the cable, the camera
settings, less delay, and fixes for problems.

## Build

Needs Rust, LLVM, the Windows SDK, Inno Setup, the Android SDK with NDK 28.2, `cargo-ndk`, and
Linux or WSL for FFmpeg. In this order:

    wsl bash ffmpeg/build.sh
    powershell -ExecutionPolicy Bypass -File obs-plugin\build.ps1
    powershell -ExecutionPolicy Bypass -File installer\build.ps1
    cd android; .\gradlew assembleRelease

The installer appears in `target\installer`. For work on the PC app alone, `cargo build --release`
is enough. Test with `cargo test --release`.

GitHub builds and releases every push to `main`; see [Releasing](docs/RELEASING.md). The website is in
`site`: `pnpm install`, then `pnpm dev`. It takes its look from the design system.

## Licences

Apache-2.0, except the OBS plugin (GPL-2.0-or-later, because it links to OBS). FFmpeg is used as
separate DLLs under LGPL-2.1-or-later. The font is a cut-down, renamed Mona Sans under the
[SIL Open Font License](desktop/fonts/OFL.txt). The Rust packages inside are listed in
[LICENSE-third-party.txt](installer/LICENSE-third-party.txt); after changing `Cargo.lock`, run
`python installer/licences.py`.

How both apps should look is in [the design system](design/design-system.html); open it in a browser.
