# Changelog

Every version of PhoneCam, newest first. The PC app, the phone app and the OBS plugin share one
version. The release workflow writes new parts from the commit messages; see
[Releasing](https://github.com/ekhassan/PhoneCam/blob/main/docs/RELEASING.md).

## [0.6.0] - 2026-12-28

### Added

- Add pairing by cable, moving from Wi-Fi to the cable, paired device lists and light and dark themes

## [0.5.0] - 2026-12-27

The first public version.

### Added

- Android app that sends the camera to the PC with low delay, over Wi-Fi or USB tethering. It
  measures which camera mode of the phone is fastest.
- Windows app with preview, camera settings, crop, aspect ratios, and the measured delay of every
  step.
- OBS source "PhoneCam Live", with the same camera settings in its properties.
- Webcam for Zoom, Teams and browsers on Windows 11.
- Pairing by QR code. The video is encrypted and never leaves your own network or cable.
