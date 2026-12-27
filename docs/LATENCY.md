# Delay measurements

Goal: 60 ms or less from real life to OBS at the 95th percentile. Phase 1 gate: camera plus
encode of about 35 ms or less at the 95th percentile on a phone that records 60 fps.

## How to test

Build the PC tool with `cargo build --release -p phonecam-desktop`. ffmpeg must be on PATH.
Run everything from the project folder in PowerShell.

### 1. Phone to OBS

Start PhoneCam on the PC and the phone, with the PhoneCam Live source visible in OBS. The PC window
then shows, once a second, where the time goes. This needs no aiming, but it trusts the phone's own
timestamps. The real test films the screen: choose **Test real delay** in the window, or, with
PhoneCam running, for a chosen time and more detail:

    target\release\bench obs --seconds 30

A pattern fills the screen: point the phone at it so that its white frame is fully in view.
Esc stops. This measures from light leaving the monitor to OBS drawing the frame.

### 2. Inside the phone

Tap **Measure camera delay** in the phone app. It tries every camera mode. `encoded` counts from
the start of a frame's exposure to the encoded frame being ready to send.

### 3. Other webcam apps

1. Start DroidCam or Iriun on the phone and PC as usual.
2. `target\release\bench list` shows the exact webcam names.
3. `target\release\bench cam "DroidCam Video" --seconds 30`. A pattern fills the screen: point
   the phone at it so that its white frame is fully in view. Esc stops.

Use the same phone, resolution and link for every app.

## Results

### PC tool self-test, 27 December 2026

Ryzen 5 5600X, RTX 4060, 120 Hz monitor. The tool films its own window at 60 fps
(`bench selftest`), so this is an upper limit for the delay the tool itself adds.

| Run | Median | 95th percentile | Worst | Frames read |
|---|---|---|---|---|
| 1 | 20.6 ms | 38.7 ms | 47.7 ms | 423 of 474 |
| 2 | 21.7 ms | 29.3 ms | 38.3 ms | 447 of 474 |

Webcam results include some of this, equally for every app. Phase 2 measures our own video
without ffmpeg.

### Galaxy A21s (SM-A217F, Android 12), 27 December 2026

Release build, back camera, dim room (30 ms exposure). All numbers are median / 95th percentile
in ms. The camera offers no fixed rate above 30 fps and no high-speed mode at 720p or 1080p.

**Light to encoded frame, 12 s runs at 720p30 H.264, screens alternated:**

| Screen | Run 1 | Run 2 | Run 3 | Average |
|---|---|---|---|---|
| Native, spinner moving | 78.1 / 95.7 | 73.1 / 84.9 | 78.0 / 90.5 | 76.4 / 90.4 |
| Flutter, spinner moving | 79.5 / 97.0 | 84.0 / 105.6 | 82.8 / 101.8 | 82.1 / 101.5 |
| Native, still screen | 71.0 / 82.7 | 73.6 / 83.1 | 73.4 / 83.0 | 72.7 / 82.9 |
| Flutter, still screen | 74.6 / 83.0 | 74.8 / 89.4 | 75.7 / 88.4 | 75.0 / 86.9 |

- **Gate (35 ms): missed.** The camera alone takes 65 to 70 ms; the encoder adds about 6 ms.
- **Flutter costs about 4 ms** at the 95th percentile on a still screen and 11 ms while animating.
  The plan's limit is 1 ms.
- **Animation costs the native screen too**, about 7 ms. The streaming screen must stay still.
- The fastest mode was 720p H.264 in all three full runs (the last one 74.3 / 80.6). HEVC was slower
  than H.264 at the 95th percentile in all three.

**Link round trip, small request and full reply, 8 s each:**

| Reply size | 5 GHz Wi-Fi, UDP (PC on Ethernet) | USB, adb |
|---|---|---|
| 64 bytes | 1.9 / 4.2, worst 109.1 | 1.9 / 2.5, worst 14.3 |
| 42 kB (a 1080p60 frame at 20 Mbps) | 6.1 / 10.6, worst 18.3 | 3.0 / 3.6, worst 9.6 |
| 150 kB (a keyframe) | 13.8 / 17.4, worst 30.8 | 7.1 / 8.3, worst 17.7 |

No reply was lost. Both links are fast enough; the camera is the problem on this phone.

The Flutter app and the `rtt` tool behind these two tables were removed in Phase 2.

### Phone to OBS on the A21s, 27 December 2026

720p30 H.264 at 8 Mbps over 5 GHz Wi-Fi, OBS 33.0.3 at 60 fps, release builds. From the start of
exposure by the phone's timestamps; typical one-second medians.

| Step | Time |
|---|---|
| Phone: camera and encoder | 69 to 75 ms |
| Encrypt, Wi-Fi, reassemble | 4 to 6 ms |
| PC: decode, convert, share | 0.7 to 1.0 ms |
| Wait for OBS's next frame | 3 to 13 ms |
| **Total** | **80 to 98 ms** |

- No frame was dropped, and the decoder never held one back.
- The total drifts over many seconds because the phone's 30 fps and OBS's 60 fps are not in step.
- PC app: 0.3% of the CPU (Ryzen 5 5600X) and 84 MB. Phone app: 27% of one core and 63 MB.
- With 5% of packets lost in a simulated network, all frames arrived undamaged in five runs. The
  95th percentile was 9 to 17 ms for the link, the worst frame 57 ms.

**Camera settings tried on the A21s, 4 s each, light to encoded frame:**

| Setting | Median / 95th percentile |
|---|---|
| Automatic, first and last run (30 ms exposure) | 72.7 / 92.1 and 70.8 / 84.2 |
| Manual 16, 8 and 4 ms exposure | 72.0 / 84.0, 69.2 / 77.6 and 69.9 / 77.5 |
| Manual 8 ms, asking for 60 fps (stayed at 30) | 74.1 / 84.4 |
| Noise reduction and sharpening off | 70.0 / 84.2 |
| 640x480 | 64.2 / 75.3 |

Only the smaller picture helped clearly. A shorter exposure should cut real delay too, but this
phone's timestamps may mark the frame and not the true start of light, which would hide it (and
make the real delay longer than shown above). The filmed test will tell.

### Phase 3 on the A21s, 27 December 2026

Same setup, with the new window and its preview open. By the phone's timestamps.

**Zoom lowers the delay.** Phone part (camera and encoder), two one-second medians per level, levels
in mixed order in one run:

| Zoom | 1 | 1.1 | 1.2 | 1.3 | 1.5 | 1.7 | 2 | 2.5 | 3 | 4 |
|---|---|---|---|---|---|---|---|---|---|---|
| ms | 69 to 72 | 72, 73 | 71, 72 | 69, 71 | 65, 65 | 59, 60 | 59, 60 | 56, 57 | 55, 56 | 54, 55 |

At 3x the total to OBS was 62 to 75 ms, against 79 to 94 ms at 1x. A likely reason: the sensor is
read row by row, and a zoomed picture is complete once its last row is in. The filmed test must
confirm it, and only this phone was measured.

- The phone's light made no difference: 69 to 72 ms on, 72 to 73 ms off.
- HEVC: 72 to 74 ms, the same as H.264 within the noise. 1080p: 77 ms.
- First start, 2 s per mode: 720p "record" won with 69.2 / 73.8, against 66.0 / 78.1 for "preview".
- PC app: 0.6% of the CPU with the preview, 0.3% minimised, and 128 MB. The memory target of 100 MB
  is missed; the window has its own graphics device.

**Windows webcam, installed version.** Windows lists it as "PhoneCam (Windows Virtual Camera)".

- Chrome: 29.8 fps at 720p and 30.2 fps at 1080p, every picture different. FFmpeg: 30 fps at both.
- PC app while the webcam is in use at 720p: 1.1% of the CPU and 99 MB.
- Phone app stopped and reopened during use: black for 4.4 s (it was closed for 4 s), then the
  picture came back without restarting the webcam.
- Switching the webcam off or closing the app removes it from the list; switching on brings it back.
- A second program gets an I/O error. Iriun and DroidCam behave the same on this PC. Windows 11 24H2
  has a setting for it: Settings > Bluetooth & devices > Cameras > the camera > Advanced camera
  options > Multi-app camera. Not tried with PhoneCam.

**Busy PC.** With every core of the PC fully loaded for 4 s, packets reached the video threads in
0.04 ms (95%: 0.05 ms), with or without raised thread priority, so the app doesn't raise it. This
was a synthetic load, not a game, and it didn't load the graphics card.

**USB tethering**, 27 December 2026, HEVC 720p30, ten one-second readings each:

| Network step | Median | Range |
|---|---|---|
| Cable, before | 8.6 ms | 3.2 to 17.5 ms |
| Cable, with 4 tiny packets after each frame | **2.2 ms** | 1.9 to 2.7 ms |
| Wi-Fi, single readings | 4.3 to 4.7 ms | |

The phone's USB driver collects packets into batches and holds an unfinished one for about 10 ms, so
the end of every frame came late. The tiny packets push it out. In a ping test, the last of 5 large
packets came back after 11.1 ms alone and after 1.7 ms with 2 tiny ones behind it. Other phones may
batch differently.

**Version 0.5 in the installed OBS**, 27 December 2026, Wi-Fi, 720p30, 1:1, 653 pictures each. From
the phone's timestamps to OBS drawing the picture, in ms:

| Step | Zoom 1, window open: median / 95% | Zoom 3, minimised: median / 95% |
|---|---|---|
| Phone | 72.8 / 77.0 | 57.6 / 61.1 |
| Network | 4.6 / 9.2 | 4.3 / 8.4 |
| PC | 0.8 / 2.1 | 0.8 / 1.3 |
| Wait for OBS's next frame | 12.1 / 15.6 | 5.9 / 12.6 |
| **Total** | **91.9 / 96.9** | **68.8 / 83.6** |

- An earlier run at zoom 1 (734 pictures) gave 84.3 / 98.2. The wait for OBS changes from run to run
  (5.7 against 12.1), as the phone and OBS don't start their frames together.
- PC app: 0.7% of the CPU with the window open, 0.4% minimised, and 75 to 79 MB (108 MB private).

### Still to measure

- The filmed test, at zoom 1 and 3, and with short exposure.
- The Windows webcam's delay.
- A phone that records 60 fps, which decides the 60 ms question.
- DroidCam and Iriun: their phone apps are not installed on the A21s.
- A two-hour run, and delay while a game is running.
