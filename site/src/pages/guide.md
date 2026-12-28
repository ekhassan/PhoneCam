---
layout: ../layouts/Text.astro
title: Guide
description: Set up PhoneCam, use a cable, choose the camera settings, get the delay down, and fix problems.
---

# Guide

## Set up

1. Run `PhoneCam-setup.exe` on the PC. Windows may warn, because it isn't signed yet: press **More
   info**, then **Run anyway**. It installs the app, the OBS plugin and, on Windows 11, the webcam.
   Restart OBS if it was open.
2. Install and open PhoneCam on the phone. Tap **Scan the code** and point it at the code in the PC
   app, or [pair with a cable](#pair-with-a-cable). The first start also measures which camera mode is
   fastest, for less than a minute.
3. In OBS, add a **PhoneCam Live** source.

Keep the phone app open while you use it. The phone and the PC must be on the same network. Video is
encrypted, and only paired devices connect.

## Use it in Zoom, Teams or a browser

On Windows 11, press **OBS / Webcam** at the bottom right of the PC app and switch **Webcam** on. Then
choose PhoneCam as the camera in Zoom, Teams or the browser.

On Windows 10, start OBS's Virtual Camera and choose that instead.

Windows lets one program use a webcam at a time. To allow more on Windows 11 24H2 or later, open
Settings > Bluetooth & devices > Cameras > PhoneCam > Advanced camera options > Multi-app camera.

## Use a cable

The cable works through USB tethering, which Android lets only you turn on. PhoneCam opens the right
screen for you.

### Pair with a cable

1. Plug the phone into the PC. Some cables can only charge; if nothing happens, try another one.
2. In the phone app, tap **Use a cable**, then **Open the setting**. Turn on USB tethering and go back
   to PhoneCam.
3. The PC app shows the phone's name. Press **Pair this phone**. It then connects over Wi-Fi too,
   without a code.

### Move from Wi-Fi to the cable

Plug the phone in. The PC app offers **Use the cable**, and the phone opens its tethering screen. Turn
it on there, then go back to PhoneCam. The picture stops for those seconds, because Android stops the
camera while its settings are open.

Press **Wi-Fi** or **Cable** at the bottom of the PC app to choose the connection. **Automatic** uses
the cable when it can, otherwise Wi-Fi.

### Block the phone's internet

The video goes straight from the phone to the PC and never uses the internet. PhoneCam makes no
internet connections at all.

Windows, however, sees a tethered phone as a way to the internet. PhoneCam offers to **block** that:
Windows then can't send anything through the phone's mobile data. It asks for permission once per
phone and stays in force, also without PhoneCam, until you switch off **Block the phone's internet**
in the same Connection panel. Do that before uninstalling if you use the phone's internet on this PC.

## Paired devices

**Settings > Paired phones** in the PC app and **Settings > Paired PCs** in the phone app list the
devices you paired, when each was last used, and whether that was over the cable or Wi-Fi. Press the
cross to remove one. It can't connect again until you pair it again, and the others stay.

Phones that you paired before this list existed share one entry. Removing it removes them all.

## Camera settings

The PC app changes the camera, resolution, zoom, brightness, focus, light, rotation, crop and aspect
ratio (16:9, 9:16, 1:1, 4:5, 4:3 or 21:9).

In OBS, the properties of **PhoneCam Live** have the same settings, except the crop. A change in one
place shows in the other, and reaches the webcam too. The source can also keep the last picture when
the phone disconnects.

## Get the delay down

The PC app always shows the delay by the phone's own clock. Press that number to see where it comes
from, and for **Test real delay**, which films the screen to measure all of it.

- **Zoom to 2x or 3x and move the phone back.** On the one phone measured so far, that saves 11 to
  16 ms.
- **Use a cable** if your Wi-Fi is busy. In our test it took 2 ms instead of 4 to 5.
- **Add light.** In a dark room the camera needs longer for each picture.

## When something doesn't work

### The PC doesn't find the phone

Check that PhoneCam is open on the phone and that both are on the same network. Guest Wi-Fi often
keeps devices apart. A cable with USB tethering always works around that.

### PhoneCam Live is missing in OBS

Close OBS completely and open it again. If it is still missing, run the installer once more.

### The webcam is black or missing

Another program may be using it. Close that first, or allow several as described above. The webcam
needs Windows 11.

### Something else

[Report it on GitHub](https://github.com/ekhassan/PhoneCam/issues). Write which phone and which
version of Windows you have.
