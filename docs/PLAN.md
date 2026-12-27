# PhoneCam: open-source phone webcam with a 60 ms limit

## Context

You want a free, open-source app that turns a phone into a webcam over cable or Wi-Fi. It should use few resources, keep delay at 60 ms or less from real life to OBS, and beat the paid apps. Android comes first, through Google Play, and iOS later.

Your decisions:
- **Code:** start from zero. Nothing is copied from `c:\Code\phone-cam-obs`; only its measurements are used as lessons.
- **Phones:** any phone people own.
- **60 ms means:** something happens in front of the camera, then it appears in OBS.
- **Release:** open source and on Google Play.

### The hard truth about 60 ms

The Galaxy A21s took **73–76 ms at best** inside the phone (30 fps, 720p, no preview; `phone-cam-obs/docs/LATENCY.md`). Only 5–15 ms of that was the encoder. The rest is Samsung's camera pipeline, which our code cannot shorten beyond choosing the fastest camera mode.

So "any phone" and "strict 60 ms" cannot both be promised. This plan handles that as follows:
- Every phone works.
- The app measures each phone and picks its fastest camera mode.
- It shows a **60 ms verified** badge only when the measured 95th percentile is 60 ms or less. Otherwise it shows the real number.
- Late frames are dropped, never queued, so delay cannot build up.

## Delay budget (60 fps phone, 60 fps OBS)

These are targets to prove in Phase 1, not measurements.

| Step | Target |
|---|---|
| Camera: light to finished frame | 35 ms or less |
| Encode (hardware H.264) | 8 ms |
| Encrypt and send | 5 ms |
| Decode and convert on the GPU | 4 ms |
| Wait for OBS's next frame | 0–17 ms, average 8 |
| **Total** | **about 60 ms average; 69 ms if every step hits its worst case** |

The budget is tight. To pass at the 95th percentile, the camera step must land nearer 25 ms, which is why Phase 1 comes before any product work.

## Stack

| Part | Choice | Why |
|---|---|---|
| Phone screens | Native: plain Android views now, SwiftUI for iOS later | Phase 1 measured about 4 ms of extra delay with Flutter on the A21s, over the 1 ms limit. It also cut the app from 28 MB to 1 MB. |
| Android video | Kotlin, Camera2, MediaCodec, straight to Rust; Android 10+ | Needed for full camera control. **Hard rule: no video frame ever enters Dart or a platform channel**, which was the old app's mistake. |
| Shared core | One small Rust library, called through JNI | One implementation of packets, encryption and clock sync, reused on iOS |
| Windows app | One Rust program: `windows` crate, `egui` drawn with `egui-directx11` | One process, no browser engine; draws nothing while minimised |
| Video decoder | Cut-down FFmpeg (LGPL, separate DLLs) with only H.264 and HEVC, decoding on the GPU through D3D11VA | One decoder for both codecs, shipped in the installer. Needs no Microsoft extension. Size target is under 10 MB, against about 95 MB for the full build. |
| OBS plugin | Small C plugin that draws a shared GPU texture in `video_render` | No CPU copies; always shows the newest frame |
| Windows webcam | Rust DLL using `MFCreateVirtualCamera` | Works in Zoom, Teams and browsers. Windows 11 only; Windows 10 users use OBS Virtual Camera. |
| Installer | Inno Setup | Installs the app, plugin and webcam DLL together |
| iOS video (later) | Thin Swift capture layer over the same core with SwiftUI screens, built on GitHub's macOS runners | No Mac needed to build. Testing needs a real iPhone. |

**Codecs:** H.264 by default, HEVC as an option.
- HEVC needs less data, which helps 4K and weak Wi-Fi. It does not reduce delay by itself, so the tuner measures both.
- HEVC is offered only when both the phone and the PC's graphics card support it. Otherwise the app uses H.264.
- Tested on this PC (RTX 4060, no Microsoft HEVC extension): 300 of 300 HEVC 1080p60 frames decoded through D3D11VA with no errors.
- HEVC is covered by patent pools, so it sits behind a build switch. Check the licensing before including it in the public release.

## How it works

### Video path

Solid lines carry video. Dotted lines carry only controls and status.

```mermaid
flowchart TD
    subgraph PHONE["Phone"]
        UI["Native screens"]
        CAM["Camera2 (Kotlin)"]
        ENC["MediaCodec hardware encoder"]
        CORE1["Rust core: encrypt and send"]
        CAM -->|"GPU surface"| ENC
        ENC -->|"direct buffer, JNI"| CORE1
        UI -.->|"controls"| CAM
    end

    subgraph PC["Windows PC"]
        CORE2["Rust core: decrypt and reassemble"]
        DEC["GPU decode: FFmpeg D3D11VA"]
        SHADER["One shader: colour, flip, rotate, crop"]
        TEX["Shared GPU texture"]
        OBS["OBS plugin"]
        PREVIEW["App preview"]
        SHM["Shared memory, only while in use"]
        VCAM["Windows 11 webcam: Zoom, Teams, browsers"]
        CORE2 --> DEC
        DEC --> SHADER
        SHADER --> TEX
        TEX --> OBS
        TEX --> PREVIEW
        TEX --> SHM
        SHM --> VCAM
    end

    CORE1 ==>|"Encrypted UDP: Wi-Fi or USB tethering"| CORE2
```

### Pairing and streaming

```mermaid
sequenceDiagram
    participant U as User
    participant P as Phone app
    participant D as PC app
    participant O as OBS

    Note over U,D: Once per phone and PC
    D->>U: Show QR code with a random key
    U->>P: Scan the QR code
    P->>P: Save the key

    Note over P,O: Every session
    D->>P: Broadcast authenticated hello
    P->>D: Reply
    D->>P: Start encrypted handshake
    P->>D: Finish handshake
    loop Every frame
        P->>D: Encrypted video packets
        alt Frame complete and on time
            D->>O: Newest frame as GPU texture
        else Packets missing, still time
            D->>P: Ask for missing packets
        else Too late
            D->>D: Drop the frame
            D->>P: Request a keyframe
        end
    end
```

### Main choices

- **One transport for both links.** USB uses Android's *USB tethering*, which gives a normal network link. The same UDP code serves cable and Wi-Fi, with no USB debugging for Play Store users.
  - Phase 1 compares tethering with `adb`. If tethering is slow or unreliable, `adb` becomes the wired option.
  - Windows may use the phone's internet while tethered. The app offers to block that per phone (default routes and DNS off, one administrator prompt). Tested on the A21s, also after turning tethering off and on.
  - With both links up, the cable is searched first, and a cable plugged in later takes over.
- **Pairing.** The PC shows a QR code holding a random key and the phone scans it once. Each session then uses one Noise handshake (`snow`, `NNpsk0`), and every packet is encrypted.
- **Finding each other.** The PC broadcasts a small authenticated hello and the phone replies. Manual IP entry is the fallback.
- **Lost Wi-Fi packets.** The PC asks for missing packets again every 12 ms while there is still time, up to 50 ms. Otherwise it drops the frame and requests a keyframe.
- **Foreground only.** The phone app streams only while open, with the screen dimmed.

## What makes it better than paid apps

1. **Automatic latency tuning.** On first run the phone tries each camera mode for about two seconds (size, frame rate, high-speed session, stream use case) and keeps the fastest.
2. **Built-in proof.** The PC shows a moving time code, you point the phone at it, and the app reads the code back from the video to report true end-to-end delay.
3. **Fair public comparison.** The same tool can open any webcam, so DroidCam, Camo and Iriun can be tested on the same phone. I found no independent measurements of them.
4. **No limits.** No ads, account, watermark or paid resolutions.

## Layout in `c:\Code\PhoneCam`

| Path | Contents |
|---|---|
| `core/` | Rust: `packet.rs`, `crypto.rs`, `reassembly.rs`, `clock.rs`, the link's two ends `phone.rs` and `pc.rs`, `jni.rs` |
| `android/` | Android app in Kotlin: `MainActivity.kt`, `Capture.kt`, `Controls.kt`, `QrScanner.kt`, `LatencyTuner.kt`, `Core.kt` |
| `design/` | `design-system.html`: how both apps look, final since 27 December 2026 (Cobalt, round corners) |
| `desktop/` | Rust: `ui.rs` (window), `view.rs` (what is in it), `look.rs` (colours and controls), `toasts.rs`, `shots.rs` (draws every state for checking), `control.rs` (settings shared with OBS), `engine.rs`, `settings.rs`, `gpu.rs`, `share.rs`, `webcam.rs`, `delay.rs` (filmed test), `net.rs`, `bin/bench.rs`; `csrc/decode.c` wraps FFmpeg |
| `ffmpeg/` | Script that builds the cut-down FFmpeg |
| `obs-plugin/` | C plugin |
| `vcam/` | Rust webcam DLL, loaded by Windows' camera service |
| `installer/`, `.github/workflows/` | Installer script and automated builds |
| `docs/` | `PLAN.md` (this plan), `LATENCY.md` (measurements) |

## Phases (each ends with something you can test)

```mermaid
flowchart TD
    P1["Phase 1: Prove the 60 ms"] --> G1{"Camera plus encode about 35 ms or less?"}
    G1 -->|"No"| R1["Stop and review the target together"]
    G1 -->|"Yes"| P2["Phase 2: Phone to OBS"]
    P2 --> G2{"Real life to OBS 60 ms or less?"}
    G2 -->|"No"| F2["Fix the slowest measured step"]
    F2 --> G2
    G2 -->|"Yes"| P3["Phase 3: Complete app"]
    P3 --> P4["Phase 4: GitHub and Google Play"]
    P4 --> P5["Phase 5: iOS"]
```

### Step 0: Save this plan in the project
- Create `c:\Code\PhoneCam\docs\PLAN.md` with this full plan, including the Mermaid diagrams. Do this first, before any code.
- From then on, `docs/PLAN.md` is the version to keep up to date.

### Phase 1: Prove the 60 ms (go/no-go)

**Status, 27 December 2026:** the Galaxy A21s misses the gate (about 83 ms against 35 ms), as expected. Flutter costs it about 4 ms, over the 1 ms limit below. Still needed: a 60 fps phone, USB tethering and the other apps. Steps and results are in [LATENCY.md](LATENCY.md).

- Build `bench.rs`: time code window, webcam reader, median and 95th-percentile report.
- Build a bare Android app that runs `LatencyTuner` and reports camera and encoder delay per mode.
- Run the same Kotlin code with a plain native screen and with a Flutter screen, in release builds. If Flutter adds more than 1 ms at the 95th percentile, use native screens (Compose, later SwiftUI) instead.
- Compare round-trip time and jitter over USB tethering, `adb` and 5 GHz Wi-Fi.
- Measure DroidCam, Camo and Iriun as a baseline.
- Test on the A21s **and at least one phone that records 60 fps**. You need to own or borrow the second phone.
- **Gate:** camera plus encode must be about 35 ms or less at the 95th percentile on the 60 fps phone. If not, we stop and review the target together before building more.

### Phase 2: Video from phone to OBS

**Status, 27 December 2026:** started without the Phase 1 gate, because the only phone available is the A21s. The video path works from the phone to OBS over Wi-Fi. By the phone's own timestamps it takes about 80 to 98 ms on the A21s, of which our own code, the network and OBS take about 13 ms. **The 60 ms gate is not met and can't be judged on this phone.** Still needed: the aimed delay test, QR pairing by hand, USB tethering, and a 60 fps phone. See [LATENCY.md](LATENCY.md).

- Core packets, encryption, QR pairing, UDP over cable and Wi-Fi.
- Cut-down FFmpeg build (H.264 and HEVC), with its real size recorded.
- GPU decode, shared texture and OBS plugin.
- The plugin records when it draws each frame, so the built-in test covers the full path to OBS.
- **Gate:** end-to-end 95th percentile of 60 ms or less on the 60 fps phone, by cable and on 5 GHz Wi-Fi.

### Phase 3: Complete app

**Status, 27 December 2026:** built, and checked on the A21s over Wi-Fi with a test copy of OBS. The installer has been run, and the installed webcam works in Chrome and FFmpeg at 720p and 1080p, 30 fps. Installing, updating and uninstalling are tested by the release workflow. **Zoom, Teams and Discord are not tested yet.** Windows lets only one program use a webcam at a time unless the user allows more in its camera settings. Zooming in to 3x cuts about 16 ms on the A21s; see [LATENCY.md](LATENCY.md). USB tethering works and is now faster than Wi-Fi. The filmed test and a 60 fps phone are still open from Phase 2.

- Camera and lens choice, resolution, flip, rotate, crop, aspect ratio presets, torch, focus and exposure lock.
- Reconnect after unplugging, live delay display, the 60 ms badge.
- Windows 11 webcam, installer, keyboard and screen-reader support.

### Phase 4: Public release

**Status, 27 December 2026:** the release workflow, changelog, privacy policy, licence lists and signing script are written; [RELEASING.md](RELEASING.md) explains them and lists the steps for SignPath and Google Play, which need the owner's own accounts. Open: the app's name on Play, the closed test, and Windows signing.

- Public GitHub repo, automated builds, privacy policy and published benchmarks.
- Apply to SignPath Foundation for free Windows signing. The publisher will show as "SignPath Foundation".
- Google Play: a new personal account needs a closed test with **12 testers for 14 days in a row** first. Android 17 also needs the local network permission. Recheck target-API and 16 KB page-size rules at this point.

### Phase 5: iOS
Not started until Android is stable.

**Not in version 1:** microphone audio, AV1, 4K tuning, background blur, macOS and Linux. Add them when users ask.

## Defaults I chose (tell me if you disagree)

- **Licence:** Apache-2.0 for the apps and core, GPL-2.0-or-later for the OBS plugin because it links to OBS. Apache-2.0 also allows others to sell copies.
- **Plugin name in OBS:** "PhoneCam Live", because an older plugin named "PhoneCam" may be installed too.
- **Name:** at least two Play Store apps already use "PhoneCam" or "Phone Cam". Pick a distinctive name before Phase 4, because the app ID is permanent after the first upload.

## Main risks

| Risk | Response |
|---|---|
| Phone cameras too slow | Phase 1 gate, tuner and honest badge |
| USB tethering blocked by a carrier, or slow | `adb` as the wired fallback |
| Decoder holds frames back | Low-delay mode; check one-in, one-out in Phase 2; correct the stream header if needed |
| HEVC patent licensing | Build switch; H.264 is always available |
| Laptops with two GPUs | The plugin reports OBS's GPU and the app decodes on that one |
| Webcam DLL runs in a restricted Windows service | Uses shared memory (one copy) instead of the GPU texture |

## Verification

- **Delay:** run the built-in test for 60 seconds per setup and record median, 95th percentile and worst in `docs/LATENCY.md`. Repeat while a game runs.
- **Core:** `cargo test` for packet parsing, tampered and replayed packets, loss, reordering and clock sync.
- **Android:** install on a real phone, stream by cable and Wi-Fi, unplug and reconnect, revoke the camera permission.
- **OBS and webcam:** check the picture in OBS, Zoom, Teams, Discord and Chrome.
- **Resources (Ryzen 5600X, 1080p60):** targets are under 2% CPU and under 100 MB of memory.
- **Stability:** a two-hour stream with no growth in delay or memory.
- Your PC has limited memory for large Rust builds, so heavy builds run one at a time with few parallel jobs.

## Sources

- [Play testing rule](https://support.google.com/googleplay/android-developer/answer/14151465?hl=en), [Android local network permission](https://developer.android.com/privacy-and-security/local-network-permission)
- [Camera pipeline depth](https://developer.android.com/reference/android/hardware/camera2/CameraCharacteristics), [Android as a USB webcam](https://source.android.com/docs/core/camera/webcam) (depends on the phone maker, so not used)
- [HEVC patent pool FAQ](https://accessadvance.com/faq/), [HEVC licensing overview](https://www.wikipedia.org/wiki/H265), [MFCreateVirtualCamera](https://learn.microsoft.com/en-us/windows/win32/api/mfvirtualcamera/nf-mfvirtualcamera-mfcreatevirtualcamera)
- [SignPath terms](https://signpath.org/terms), [OBS plugin licensing](https://obsproject.com/forum/threads/forum-resource-and-ip-policy.178569/)
- [Camo pricing](https://reincubate.com/camo/pricing), [DroidCam OBS](https://obsproject.com/forum/resources/droidcam-obs-camera.1308/)
