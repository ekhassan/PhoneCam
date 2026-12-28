# PhoneCam website

## Context

PhoneCam 0.5.0 is released, but the only page about it is the GitHub README. Streamers and other users need a page that shows what it does and gives them the two downloads. The site also gives Google Play and SignPath a proper home page to look at.

Your choices: a **product page plus guides** on **GitHub Pages**, a first screen with the **phone and PC together**, **Lenis, Tempus, Motion and Tailwind**, a **page transition**, the **emil-design-eng** skill as the rule book for movement, and a site that is **very engaging and out of the box**. Two strict rules: **only pnpm**, and **DRY** (nothing is written twice). **Anime.js** is only a backup.

(The app itself is planned in `docs/PLAN.md`; this plan is only about the website.)

## The idea: the page is the product

Other webcam sites show a video of their app. Here, visitors **use** PhoneCam before they download it.

1. **Grab the phone.** On the first screen, you can drag the phone. Its camera looks at a drawn room, and wherever you move it, the picture in the OBS window moves too. Let go, and it swings back onto the PC screen, as in the app icon.
2. **Feel the delay.** The OBS picture really follows your hand late, by the measured time. A slider changes it: 69, 84 (today), 200 (for comparison). Nobody understands "84 ms" as a number; here you feel it in your hand. I know of no other webcam site that does this.
3. **Turn the knobs.** Zoom, mirror, light, brightness and aspect ratio work on the page. The app window and the OBS window change together, which is exactly what the real app does. The phone's light brightens the drawn room.
4. **The lens.** Pages change through a round opening that grows from the link you clicked.
5. **The handover.** At the end, the drawn phone turns around and shows a real QR code. Scan it, and the Android download opens on your own phone.

Everything runs in the visitor's browser with drawn pictures. It never asks for their camera.

## Stack

| Part | Choice | Job |
|---|---|---|
| Framework | **Astro** 7.5.3 | Turns pages and your existing Markdown into plain HTML. No React needed. |
| Styling | **Tailwind CSS** 4.3.5 with `@tailwindcss/vite` | Works with Astro 7's Vite 8 (checked) |
| Animation | **Motion** 15.0.3 | Springs for the phone, scenes that react to scrolling |
| Smooth scroll | **Lenis** 1.3.32 | Smooths the mouse wheel on top of the browser's own scrolling. Touch stays native. |
| One clock | **Tempus** 1.0.0 | Runs scrolling, dragging and drawing in one frame, in a fixed order |
| Page transition | Astro's `<ClientRouter />`, built in | With a fallback for browsers that lack the feature |
| QR code | **uqr** 0.1.3, only while building | Draws the download code |
| Packages | **pnpm** only | See the rules below |
| Hosting | GitHub Pages through GitHub Actions | Free, same repository, own domain possible later |

All are MIT-licensed and bundled into the site, so it loads nothing from other companies. No analytics and no cookies, which fits the "no data collected" promise.

**Anime.js is not installed.** For every movement the order is: CSS, then Motion, and Anime.js 5.1.0 (MIT) only if both can't do it. Nothing in this plan needs it. The one likely case is turning one SVG shape into another: Motion needs a second library for that, Anime.js has it built in. If it comes up, I tell you what is missing and ask before installing, and only that part of it gets bundled.

## Strict rules

**Only pnpm.** `package.json` names pnpm 12.29.0 (the version on your PC) and refuses npm. There is only `pnpm-lock.yaml`. GitHub uses the same version through `pnpm/action-setup` (v6.1.1, pinned) and `pnpm install --frozen-lockfile`.

**DRY: every fact has one home.**

| What | Its only home | How the site gets it |
|---|---|---|
| Colours, corners, curves | `design/design-system.html`, first block | `site/src/lib/design.ts` reads it at build time |
| Icon, drawings of room, lens and icons | The same file's `<symbol>`s | The same reader; `<Icon name="…">` puts only the used ones in a page |
| Fonts | The same file | The same reader writes them as three font files |
| Version | Top of `CHANGELOG.md` | `site/src/data/facts.ts` |
| Changelog, privacy text | `CHANGELOG.md`, `docs/PRIVACY.md` | Read directly |
| Setup and help | `site/src/content/guide/` | The README only links there |
| Delay numbers, download addresses, menu, questions | `site/src/data/facts.ts` | Every page, the delay slider and the link previews use these |
| Page frame, buttons, sections | One Astro component each | No repeated class lists; a list of similar things is a loop over data |
| Curves and durations for scripts | The theme's CSS variables | Scripts read them, no second copy |
| Drag, scroll and clean-up code | `clock.js` | Every scene registers there; none has its own loop |

The design file still opens by itself in a browser. Its starting colour changes from hue 222 to your final choice, Cobalt (262), so it is right for both.

**Tailwind, from the three pages you linked** (`site/src/styles/site.css`, no config file)
- **Theme:** `@theme inline` with `--color-*: initial`, `--radius-*: initial`, `--ease-*: initial`, so only PhoneCam's own colours, corners and curves exist. Each one only points to a variable of the design file (`--color-accent: var(--accent)`), so no value is copied.
- **Preflight:** stays on. Lists that are really lists get `role="list"`, because Preflight removes their style and some screen readers then ignore them.
- **Directives:** `@utility` for the two shapes that Tailwind can't express (the tick scale and the lens ring), `@custom-variant` for `[data-theme]` and the dragging state. Repeated pieces become Astro components, not `@apply`.

**One clock** (`site/src/scripts/clock.js`): `Tempus.patch()` takes in every loop, including Motion's. Order: Lenis (-1), hand position (0), delayed picture (1). Lenis is created once and lives across pages; `astro:after-swap` measures the new page and restores the position, `astro:page-load` starts the page's scenes, `astro:before-swap` stops the old ones.

**Delay demo** (`site/src/scripts/delay-demo.js`): keeps the phone's last positions with their times and draws the one from *n* ms ago. A small text says that your own screen adds a little more.

## Movement, by the emil-design-eng rules

| Where | Movement | Rule behind it |
|---|---|---|
| Phone drag | Follows the finger 1:1; on release a spring with your speed (`duration .5, bounce .2`) | Springs only for what a hand moves; can be caught mid-flight |
| Between pages | The next page opens like a lens from the pressed link, 900 ms (looks like 800), while the old one goes out of focus. Header stays. | Shows where you went; happens now and then |
| First visit | One sequence: phone lands, picture reaches OBS, times appear one by one (60 ms apart) | The one big moment |
| Delay section, app windows | Tied to scrolling, stops when you stop | Explains; never plays by itself |
| Buttons | `scale(.97)` on press, 160 ms; hover only with a mouse | Feedback |
| Keyboard, slider values, text you read | No animation | Used often, or would disturb |

Only `transform`, `opacity` and `clip-path` move. **No** fade-in on every section, no moving cursor, no loading screen, no scroll that takes control away.

**Reduced motion:** no smooth scrolling, a short fade between pages, still scenes; the demo works with its sliders. **Keyboard:** the phone moves with the arrow keys. **Without JavaScript:** a finished still scene, all text, and working links.

## Pages

| Address | Content | Source |
|---|---|---|
| `/` | Product page | `site/src/pages/index.astro` |
| `/guide/` | Setup, cable, OBS settings, webcam in Zoom and Teams, lower delay, problems and fixes | New Markdown, moved from `README.md` |
| `/changelog/` | Every version | `CHANGELOG.md`, read at build time |
| `/privacy/` | Privacy policy | `docs/PRIVACY.md`, read at build time |
| 404 | "No picture here", with the lens closed and a way back | `site/src/pages/404.astro` |

**Product page, top to bottom:** (1) grab the phone, with both download buttons visible at once; (2) feel the delay; (3) turn the knobs; (4) OBS, Zoom, Teams, browsers; (5) private and free; (6) three steps and the QR handover; (7) questions: Windows warning, iPhone, Windows 10.

**Honest numbers only.** The page says "84 to 92 ms on a Galaxy A21s from 2020, 69 ms at 3x zoom". The existing test screenshots show an invented "48 ms, verified" and must **not** be used. The 200 ms mark is only called "for comparison", without naming another app, because I haven't measured any.

## Files

| Path | What |
|---|---|
| `site/package.json`, `pnpm-lock.yaml`, `astro.config.mjs` | The packages with exact versions. The site is the home page (`/`) everywhere, except where GitHub Pages says otherwise (`SITE_BASE`) |
| `site/src/layouts/Page.astro` | Head, header, footer, link previews, `<ClientRouter />` |
| `site/src/lib/design.ts`, `site/src/data/facts.ts` | The two places that feed everything else |
| `site/src/components/` | `Scene` (room, phone, PC, OBS), `Scale`, `Knobs`, `Button`, `Section`, `Icon`, `Handover` |
| `site/src/scripts/` | `clock.js`, `scene.js`, `delay-demo.js` |
| `site/src/styles/site.css` | Tailwind and the theme |
| `site/public/` | Licences and link preview picture |
| `.github/workflows/website.yml` | Build and publish |

**Changed:**
- `design/design-system.html`: starts with Cobalt, and marks where its shared block begins and ends.
- `.github/changelog.py`: commits that start with `site:` don't count, so the website never causes an app release.
- `.github/workflows/release.yml`: ignore pushes that only touch `site/` or the website workflow.
- `CHANGELOG.md`: its one relative link becomes a full address, so it also works on the site.
- `docs/PRIVACY.md`: one line saying that GitHub hosts the website and sees visitors' internet addresses.
- `README.md`: shorter, with links to the site and guide. `.gitignore`: `site/node_modules`, `site/dist`, `site/.astro`.

## Publishing

`website.yml` runs when `site/`, `CHANGELOG.md` or `docs/PRIVACY.md` changes on `main`, **and after every finished Release run**, because the changelog that the release workflow pushes doesn't start other workflows. Pull requests are only built. Actions are pinned to exact versions, as in `release.yml`.

## Steps

1. Create the project in `site/` with `pnpm` (downloads the packages above), the two source files, theme and layout.
2. Build the first screen with the draggable phone and the delay slider, plus the change between two pages. Then **you play with it in your browser** on a local address, also on your phone, and say what to change before I build the rest.
3. Build the knobs, the QR handover, the other sections, guide, changelog and privacy pages.
4. Review all movement once with the skill's "Never Ship" list, in slow motion. Search the site once for anything written twice. Then add the workflow and the changes above.
5. Commit as `site: …`, turn on GitHub Pages, push to `main`, and set the repository's website link. **Approving this plan includes making the site public.**

## Checks

- **Delay demo is true:** a test feeds known positions and times and expects the picture *n* ms late, within one frame.
- **Drag:** mouse, finger, second finger, leaving the window, catching it mid-flight; the page still scrolls when you swipe beside the phone.
- **Transition:** Back and Forward, fast double clicks, a click during a transition, from the middle of a long page; Chrome and Firefox (fallback).
- **Scrolling:** wheel, touchpad, Page Down, find-in-page, section links. The Tempus profiler shows frames under 16 ms on this PC and on the A21s; still one loop after ten page changes.
- Reduced motion, no JavaScript, keyboard only, 200% text; 360, 768, 1280 and 1920 pixels wide without sideways scrolling.
- Lighthouse 95 or more in every category. All JavaScript under 60 KB compressed, the first screen under 300 KB. No requests to other domains.
- **DRY:** change one colour in the design file, the version in the changelog and one delay number: each change shows everywhere after a build. No colour values or delay numbers in components.
- **pnpm:** `npm install` is refused; no other lock file exists.
- `pnpm build` passes; internal links and both downloads work. `python .github/changelog.py --test` with a new case for `site:`; the push starts **no** app release.
- After publishing: open the live pages, download both files, scan the QR code.

## Later, when needed

- Own domain: choose the app's final name first, because other apps are called PhoneCam. Then nothing in the site changes; GitHub Pages passes the new address to the build.
- Blog, other languages, light theme, video of the real app.
