// Every fact that more than one place shows.
import changelog from '../../../CHANGELOG.md?raw';
import { url } from '../lib/design.ts';

export { url };

export const NAME = 'PhoneCam';
export const DESCRIPTION =
  "Turn your Android phone into a webcam for OBS, Zoom and Teams on Windows, over Wi-Fi or a cable. Free and open source, and it collects nothing.";
export const VERSION = changelog.match(/^## \[([\d.]+)\]/m)![1];
export const AUTHOR = { name: 'Muhammad Ehtasham-Ul-Hassan', handle: 'ekhassan', href: 'https://github.com/ekhassan' };
export const REPO = `${AUTHOR.href}/PhoneCam`;

const latest = `${REPO}/releases/latest/download/`;
export const DOWNLOADS = [
  { name: 'Windows', icon: 'pc', href: `${latest}PhoneCam-setup.exe`, needs: 'Windows 10 or 11' },
  { name: 'Android', icon: 'phone', href: `${latest}PhoneCam.apk`, needs: 'Android 10 or later' },
];

export const MENU = [
  { name: 'Guide', href: url('guide/') },
  { name: 'Changelog', href: url('changelog/') },
  { name: 'Source code', href: REPO },
];
export const ISSUES = `${REPO}/issues`;
/** The lists of links at the end of every page */
export const LINKS = [
  { name: 'Download', links: DOWNLOADS },
  { name: 'Read', links: [...MENU.slice(0, 2), { name: 'Privacy', href: url('privacy/') }] },
  { name: 'Take part', links: [MENU[2], { name: 'Report a problem', href: ISSUES }] },
];

/** Milliseconds from real life to OBS. Measured on a Galaxy A21s, see docs/LATENCY.md. */
export const DELAYS = [
  { ms: 69, name: '3x zoom' },
  { ms: 84, name: 'Today', now: true },
  { ms: 200, name: 'Slow' },
];
export const TODAY = DELAYS.find((d) => d.now)!.ms;
export const ZOOMED = DELAYS[0].ms;

/** Where today's delay goes, from the same measurements */
export const PARTS = [
  { name: 'Phone', ms: 72.8, kind: 'a', text: 'The camera collects light and reads the picture row by row. Then the phone makes it small enough to send. This is almost all of it, and a faster camera needs less.' },
  { name: 'Wi-Fi', ms: 4.6, kind: 'b', text: 'Encrypted, sent, and put together again. A cable takes about half of this.' },
  { name: 'PC', ms: 0.8, kind: 'c', text: 'Unpacked on the graphics card and handed to OBS.' },
  { name: 'Waiting for OBS', ms: 5.7, kind: 'd', text: 'OBS draws 60 times a second. The picture waits for its turn.' },
];

/** The camera settings that the PC app and OBS share */
export const CONTROLS = [
  { name: 'zoom', label: 'Zoom', type: 'range', min: 1, max: 3, step: 0.1, value: 1, unit: 'x' },
  { name: 'brightness', label: 'Brightness', type: 'range', min: -10, max: 10, step: 1, value: 0, unit: '' },
  { name: 'mirror', label: 'Mirror', type: 'checkbox' },
  { name: 'light', label: 'Phone’s light', type: 'checkbox' },
] as const;
export const SHAPES = [[16, 9], [9, 16], [1, 1], [4, 5], [4, 3], [21, 9]].map(([w, h]) => ({ name: `${w}:${h}`, ratio: w / h }));

export const PLACES = [
  { key: 'obs', name: 'OBS', how: 'Add the PhoneCam Live source. All camera settings are in its properties.', needs: 'Windows 10 and 11' },
  { key: 'call', name: 'Zoom and Teams', how: 'Choose PhoneCam as the camera, like any other webcam.', needs: 'Windows 11' },
  { key: 'web', name: 'Your browser', how: 'Video calls and other pages that ask for a camera find PhoneCam in their list.', needs: 'Windows 11' },
];

/** The free versions with an Android phone and a Windows PC, from the apps' own pages. Read them again before changing the date */
export const COMPARED = '28 December 2026';
export const APPS = [
  { name: NAME },
  { name: 'Camo', href: 'https://camo.com/pricing' },
  { name: 'DroidCam', href: 'https://droidcam.app/pro-info.html' },
  { name: 'Iriun', href: 'https://play.google.com/store/apps/details?id=com.jacksoftw.webcam' },
];
export const COMPARISON: [string, ...(string | boolean)[]][] = [
  ['Sharpest picture', '1080p', '720p', '480p', '4K'],
  ['No watermark', true, true, 'Only in 480p', false],
  ['No ads', true, true, false, false],
  ['Its own source in OBS', true, false, true, false],
  ['Data collected', 'None', 'Usage and errors', 'Usage, also for ads', 'None'],
  ['Source code', 'Open', 'Closed', 'Partly open', 'Closed'],
  ['Paid version', 'None', '$74.99 a year', 'One-time or yearly', 'In-app purchase'],
  ['Works with iPhone', false, true, true, true],
];

export const QUESTIONS = [
  { ask: 'Why does Windows warn me about the installer?', answer: 'Because it isn’t signed yet, and new programs without a signature get that warning. Press More info, then Run anyway. The installer is built in public by GitHub from the source code.' },
  { ask: 'Does it work with an iPhone?', answer: 'Not yet. PhoneCam is for Android 10 and later.' },
  { ask: 'What do I need to do on Windows 10?', answer: 'OBS works the same. For Zoom, Teams and browsers, start the Virtual Camera in OBS and choose that, because the PhoneCam webcam needs Windows 11.' },
  { ask: 'Does it send sound?', answer: 'No. PhoneCam never uses the microphone. Keep the one you have.' },
  { ask: 'Does the cable use my mobile data?', answer: 'The video goes straight from the phone to the PC and never touches the internet. Windows may use the phone’s internet for other things, so PhoneCam offers to block that.' },
  { ask: `Will my phone be faster than ${TODAY} ms?`, answer: 'It depends on its camera. One that records 60 pictures a second should be faster, but only one phone has been measured so far. PhoneCam always shows the number for yours.' },
];
