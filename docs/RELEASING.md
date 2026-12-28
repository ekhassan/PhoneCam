# Releasing

Every push to `main` that changes something for users becomes a release: the
[workflow](../.github/workflows/release.yml) tests and builds both apps, decides the version, writes
the changelog and publishes the files on GitHub. Pull requests are only built and tested.

## Versions and changelog

The version at the top of [CHANGELOG.md](../CHANGELOG.md) is the version of everything. The
workflow writes it from the commit messages since the last release:

| Commit message | In the changelog | Version |
|---|---|---|
| `Add …` or `feat: …` | Added | 0.5.0 → 0.6.0 |
| `Fix …` or `fix: …` | Fixed | 0.5.0 → 0.5.1 |
| `Remove …` | Removed | 0.5.0 → 0.5.1 |
| Anything else | Changed | 0.5.0 → 0.5.1 |
| `feat!: …` or `fix!: …` (old things stop working) | marked as breaking | 0.5.0 → 0.6.0, later 1.2.0 → 2.0.0 |
| `docs:`, `site:`, `ci:`, `test:`, `chore:`, `build:`, `style:` | nothing | no release |

- Write the first line of a commit for users, because they will read it.
- After a release, run `git pull` before your next commit: the workflow adds the changelog to `main`.
- To write the text yourself or choose the number (such as 1.0.0), add a part with a new version at
  the top of `CHANGELOG.md`. It is released exactly like that.

## Once: the Android key

    powershell -ExecutionPolicy Bypass -File android\make-key.ps1

It asks for a new password, makes the key and stores both as secrets on GitHub. **Back up the file
and the password.** Phones only accept updates signed with the same key. A phone with an app you
built yourself has to remove that first, and pair again.

## Windows signing (SignPath Foundation)

Without a signature, Windows warns about the installer. SignPath signs open-source projects for
free. After the first release:

1. Turn on two-factor sign-in for GitHub; [the terms](https://signpath.org/terms) require it.
2. Apply at [signpath.org](https://signpath.org) with the address of the repository.
3. Once accepted, add their signing step after "Build the installer" in the workflow, and this line
   to the README: "Free code signing provided by SignPath.io, certificate by SignPath Foundation".

## Google Play

1. **Decide the name first.** Other apps on Play are already called PhoneCam. The app's id,
   `app.phonecam.phonecam`, can never change after the first upload.
2. Make a [developer account](https://play.google.com/console/signup). It costs 25 US dollars once,
   and Google checks who you are.
3. Create the app and upload `PhoneCam.aab` from the workflow's run page, under *Artifacts* >
   *google-play*. To let people switch between the APK from GitHub and Play without removing the
   app, choose your own key when Play asks about app signing.
4. Fill in the forms with the answers below.
5. A new personal account needs a closed test:
   [12 testers for 14 days in a row](https://support.google.com/googleplay/android-developer/answer/14151465).
   Only then can you ask to publish.

| Question | Answer |
|---|---|
| Privacy policy | `https://github.com/ekhassan/PhoneCam/blob/main/docs/PRIVACY.md` |
| Data safety | No data collected, no data shared |
| Ads | No |
| App access | Everything works without an account, but it needs the free PC app: link the release page |
| Content rating | Utility; no to every question |
| Category | Video Players & Editors |

**Short description** (80 letters at most):

> Use your phone as a low-delay webcam for OBS and Zoom, by Wi-Fi or USB cable.

**Full description:**

> PhoneCam turns your phone into a webcam for your Windows PC, by Wi-Fi or USB cable.
>
> It is made for little delay. The app measures which camera mode of your phone is fastest, never
> queues old pictures, and the PC shows the real delay of every step.
>
> - An OBS source, and a webcam for Zoom, Teams and browsers on Windows 11
> - Zoom, brightness, focus, light, crop, mirror and aspect ratios, all from the PC
> - Encrypted, straight from phone to PC. No account and no server.
> - Free and open source. No ads, no watermark, no locked resolutions.
>
> You need the free PC app from github.com/ekhassan/PhoneCam (Windows 10 or 11).

Play also wants an icon (512 × 512), a banner (1024 × 500) and at least two screenshots.

The rules were checked in December 2026: the app targets API 36, which Play has required since August
2026, and its library fits 16 KB memory pages. When it moves to API 37, it has to ask for
[the local network permission](https://developer.android.com/privacy-and-security/local-network-permission).
