//! The user's settings and the phone's description of itself, both as `name=value` lines.
//! android/.../Controls.kt reads and writes the phone's side of them.

use crate::Res;
use egui::ThemePreference as Theme;
use std::path::PathBuf;

/// How the picture is turned before anyone sees it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct View {
    /// Clockwise quarter turns.
    pub turns: u8,
    pub mirror: bool,
    /// Percent cut from the left, right, top and bottom of the turned picture.
    pub crop: [u8; 4],
    /// Width and height of the shape cut from the middle of what `crop` leaves; None keeps it all.
    pub aspect: Option<(u8, u8)>,
}

pub const MAX_CROP: u8 = 45;

/// The themes, as settings.txt and as the window name them.
pub const THEMES: [(Theme, &str, &str); 3] = [
    (Theme::System, "system", "System"),
    (Theme::Light, "light", "Light"),
    (Theme::Dark, "dark", "Dark"),
];

/// Which way to the phone may be used.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Link {
    /// The cable if there is one, else Wi-Fi.
    #[default]
    Auto,
    Cable,
    Wifi,
}

pub const LINKS: [(Link, &str, &str); 3] = [
    (Link::Auto, "auto", "Automatic"),
    (Link::Cable, "cable", "Cable"),
    (Link::Wifi, "wifi", "Wi-Fi"),
];

/// The shapes offered, and what each is good for.
pub const ASPECTS: [((u8, u8), &str); 6] = [
    ((16, 9), "YouTube, Twitch, Zoom"),
    ((9, 16), "TikTok, Shorts, Reels"),
    ((1, 1), "square"),
    ((4, 5), "Instagram portrait"),
    ((4, 3), "classic"),
    ((21, 9), "cinema"),
];

impl View {
    /// Output size for a `w` x `h` picture, and the rows that turn an output pixel (x, y, 1)
    /// into the source pixel to show there.
    pub fn map(&self, w: u32, h: u32) -> ((u32, u32), [[f32; 3]; 2]) {
        let (tw, th) = if self.turns % 2 == 1 { (h, w) } else { (w, h) };
        let (left, top, width, height) = self.cut(tw, th);
        // The turned picture's x and y, from an output pixel.
        let x = if self.mirror {
            [-1.0, 0.0, (tw - left) as f32]
        } else {
            [1.0, 0.0, left as f32]
        };
        let y = [0.0, 1.0, top as f32];
        let from_end = |v: [f32; 3], size: u32| [-v[0], -v[1], size as f32 - v[2]];
        let rows = match self.turns % 4 {
            0 => [x, y],
            1 => [y, from_end(x, h)],
            2 => [from_end(x, w), from_end(y, h)],
            _ => [from_end(y, w), x],
        };
        ((width, height), rows)
    }

    /// The part that is kept of a turned `tw` x `th` picture: left, top, width and height.
    pub fn cut(&self, tw: u32, th: u32) -> (u32, u32, u32, u32) {
        // Even, so colour stays aligned.
        let cut = |size: u32, percent: u8| size * percent.min(MAX_CROP) as u32 / 100 / 2 * 2;
        let [left, right, top, bottom] = [
            cut(tw, self.crop[0]),
            cut(tw, self.crop[1]),
            cut(th, self.crop[2]),
            cut(th, self.crop[3]),
        ];
        let (mut left, mut top) = (left, top);
        let (mut width, mut height) = (tw - left - right, th - top - bottom);
        if let Some((across, down)) = self.aspect {
            let (across, down) = (across as u32, down as u32);
            let shape = (
                width.min(height * across / down) / 2 * 2,
                height.min(width * down / across) / 2 * 2,
            );
            left += (width - shape.0) / 4 * 2;
            top += (height - shape.1) / 4 * 2;
            (width, height) = shape;
        }
        (left, top, width, height)
    }
}

/// Turns what the user sees, and its cut with it. Mirroring comes after turning, so a mirrored
/// picture has to turn the other way.
pub fn turn(view: &mut View, right: u8) {
    let turns = if view.mirror { 4 - right } else { right };
    view.turns = (view.turns + turns) % 4;
    view.crop = turned(view.crop, right);
}

/// The cut (left, right, top, bottom) after this many turns to the right, so that the same part of
/// the picture stays.
pub fn turned([left, right, top, bottom]: [u8; 4], turns: u8) -> [u8; 4] {
    match turns {
        0 => [left, right, top, bottom],
        // What was at the bottom is now at the left.
        _ => turned([bottom, top, left, right], turns - 1),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub camera: String,
    /// "1280x720@30", or "auto" for the phone's fastest mode.
    pub size: String,
    pub hevc: bool,
    pub mbps: u32,
    pub torch: bool,
    pub zoom: f32,
    pub brightness: i32,
    pub lock_focus: bool,
    pub lock_exposure: bool,
    pub view: View,
    /// Where to look for the phone if the network blocks the search; empty to search.
    pub address: String,
    pub link: Link,
    pub preview: bool,
    pub webcam: bool,
    /// Light, dark, or the same as Windows.
    pub theme: Theme,
    /// The last filmed delay test: 95th percentile in ms, and the phone and mode it was for.
    pub tested: Option<(f64, String)>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            camera: String::new(),
            size: "auto".into(),
            hevc: false,
            mbps: 8,
            torch: false,
            zoom: 1.0,
            brightness: 0,
            lock_focus: false,
            lock_exposure: false,
            view: View::default(),
            address: String::new(),
            link: Link::Auto,
            preview: true,
            webcam: false,
            theme: Theme::System,
            tested: None,
        }
    }
}

impl Settings {
    /// What the phone needs to know.
    pub fn for_phone(&self) -> String {
        let flag = |on: bool| on as u8;
        format!(
            "camera={}\nsize={}\nhevc={}\nmbps={}\ntorch={}\nzoom={}\nbrightness={}\n\
             lock_focus={}\nlock_exposure={}",
            self.camera,
            self.size,
            flag(self.hevc),
            self.mbps,
            flag(self.torch),
            self.zoom,
            self.brightness,
            flag(self.lock_focus),
            flag(self.lock_exposure),
        )
    }

    /// The light and the locks belong to one moment, so they are never remembered.
    pub fn forget_moment(&mut self) {
        (self.torch, self.lock_focus, self.lock_exposure) = (false, false, false);
    }

    /// Call after changing the camera or its mode: a camera that starts again would hold unfinished
    /// settings, and another one has its own zoom and brightness.
    pub fn restarted(&mut self, before: &Self) {
        if (&self.camera, &self.size, self.hevc) != (&before.camera, &before.size, before.hevc) {
            self.forget_moment();
            if self.camera != before.camera {
                (self.zoom, self.brightness) = (1.0, 0);
            }
        }
    }

    /// A change made in OBS, as one `name=value` line. Any program can write there, so only what
    /// belongs to the picture and what this phone can do is accepted.
    pub fn ask(&mut self, line: &str, info: &PhoneInfo) {
        let Some((name, value)) = line.split_once('=') else {
            return;
        };
        let before = self.clone();
        let on = value == "1";
        let camera = info.camera(&self.camera);
        let mode = |c: &CameraInfo| c.modes.iter().any(|m| m == value);
        match name {
            "camera" if value.is_empty() || info.cameras.iter().any(|c| c.id == value) => {
                self.camera = value.into();
            }
            "size" if value == "auto" || camera.is_some_and(mode) => self.size = value.into(),
            "zoom" => {
                if let (Some(v), Some(c)) = (finite(value), camera) {
                    self.zoom = v.clamp(c.zoom.0, c.zoom.1);
                }
            }
            "brightness" => {
                if let (Ok(v), Some(c)) = (value.parse::<i32>(), camera) {
                    self.brightness = v.clamp(c.brightness.0, c.brightness.1);
                }
            }
            "torch" => self.torch = on,
            "lock_focus" => self.lock_focus = on,
            "lock_exposure" => self.lock_exposure = on,
            "aspect" => self.view.aspect = aspect(value),
            "mirror" if on != self.view.mirror => {
                self.view.mirror = on;
                self.view.crop.swap(0, 1);
            }
            "turns" => {
                let wanted = value.parse().unwrap_or(self.view.turns);
                while wanted < 4 && self.view.turns != wanted {
                    turn(&mut self.view, 1);
                }
            }
            _ => {}
        }
        self.restarted(&before);
    }

    fn to_text(&self) -> String {
        let [left, right, top, bottom] = self.view.crop;
        let mut kept = self.clone();
        kept.forget_moment();
        let mut text = format!(
            "{}\nturns={}\nmirror={}\ncrop={left},{right},{top},{bottom}\naddress={}\n\
             link={}\npreview={}\nwebcam={}\ntheme={}",
            kept.for_phone(),
            self.view.turns,
            self.view.mirror as u8,
            self.address,
            LINKS.iter().find(|l| l.0 == self.link).map_or("", |l| l.1),
            self.preview as u8,
            self.webcam as u8,
            THEMES
                .iter()
                .find(|t| t.0 == self.theme)
                .map_or("", |t| t.1),
        );
        if let Some((across, down)) = self.view.aspect {
            text += &format!("\naspect={across}:{down}");
        }
        if let Some((ms, what)) = &self.tested {
            text += &format!("\ntested={ms:.1},{what}");
        }
        text
    }

    /// Anything missing or damaged keeps its default.
    fn from_text(text: &str) -> Self {
        let mut s = Self::default();
        for (name, value) in lines(text) {
            let on = value == "1";
            match name {
                "camera" => s.camera = value.into(),
                "size" => s.size = value.into(),
                "hevc" => s.hevc = on,
                "mbps" => s.mbps = value.parse().map_or(s.mbps, |v: u32| v.clamp(1, 50)),
                "zoom" => s.zoom = finite(value).unwrap_or(s.zoom),
                "brightness" => s.brightness = value.parse().unwrap_or(0),
                "turns" => s.view.turns = value.parse().map_or(0, |t: u8| t % 4),
                "mirror" => s.view.mirror = on,
                "crop" => {
                    for (slot, v) in s.view.crop.iter_mut().zip(value.split(',')) {
                        *slot = v.parse().map_or(0, |v: u8| v.min(MAX_CROP));
                    }
                }
                "aspect" => {
                    s.view.aspect = aspect(value);
                }
                "address" => s.address = value.into(),
                "link" => {
                    let known = LINKS.iter().find(|l| l.1 == value);
                    s.link = known.map_or(s.link, |l| l.0);
                }
                "preview" => s.preview = on,
                "webcam" => s.webcam = on,
                "theme" => {
                    let known = THEMES.iter().find(|t| t.1 == value);
                    s.theme = known.map_or(s.theme, |t| t.0);
                }
                "tested" => {
                    s.tested = value
                        .split_once(',')
                        .and_then(|(ms, what)| Some((ms.parse().ok()?, what.into())));
                }
                _ => {}
            }
        }
        s
    }

    pub fn load() -> Self {
        let text = folder().and_then(|f| Ok(std::fs::read_to_string(f.join("settings.txt"))?));
        Self::from_text(&text.unwrap_or_default())
    }

    pub fn save(&self) -> Res<()> {
        let folder = folder()?;
        std::fs::create_dir_all(&folder)?;
        Ok(std::fs::write(folder.join("settings.txt"), self.to_text())?)
    }
}

fn lines(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.lines().filter_map(|l| l.split_once('='))
}

fn aspect(text: &str) -> Option<(u8, u8)> {
    let mut known = ASPECTS.iter().map(|a| a.0);
    known.find(|(w, h)| format!("{w}:{h}") == text)
}

fn finite(text: &str) -> Option<f32> {
    text.parse().ok().filter(|v: &f32| v.is_finite())
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CameraInfo {
    pub id: String,
    pub name: String,
    pub torch: bool,
    pub zoom: (f32, f32),
    pub brightness: (i32, i32),
    pub modes: Vec<String>,
}

/// What the phone says about itself.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PhoneInfo {
    pub name: String,
    /// Empty for versions of its app before 0.6.
    pub id: String,
    /// It hangs on a USB cable, perhaps without tethering.
    pub plugged: bool,
    pub hevc: bool,
    pub cameras: Vec<CameraInfo>,
    /// The mode in use, empty while the camera is off.
    pub now: String,
    pub error: String,
}

impl PhoneInfo {
    pub fn parse(text: &str) -> Self {
        let mut info = Self::default();
        for (name, value) in lines(text) {
            match name {
                "phone" => info.name = value.into(),
                "id" => info.id = value.into(),
                "plugged" => info.plugged = value == "1",
                "hevc" => info.hevc = value == "1",
                "camera" => info.cameras.extend(CameraInfo::parse(value)),
                "now" => info.now = value.into(),
                "error" => info.error = value.into(),
                _ => {}
            }
        }
        info
    }

    /// The camera the phone uses for this setting: an unknown one means its first back camera.
    pub fn camera(&self, id: &str) -> Option<&CameraInfo> {
        let exact = self.cameras.iter().find(|c| c.id == id);
        exact
            .or_else(|| self.cameras.iter().find(|c| c.name.starts_with("Back")))
            .or(self.cameras.first())
    }
}

impl CameraInfo {
    fn parse(value: &str) -> Option<Self> {
        let f: Vec<&str> = value.split(';').collect();
        let &[id, name, torch, zoom_from, zoom_to, dark, bright, modes] = f.as_slice() else {
            return None;
        };
        let zoom = (finite(zoom_from)?, finite(zoom_to)?);
        let brightness = (dark.parse().ok()?, bright.parse().ok()?);
        (zoom.0 > 0.0 && zoom.0 <= zoom.1 && brightness.0 <= brightness.1).then(|| Self {
            id: id.into(),
            name: name.into(),
            torch: torch == "1",
            zoom,
            brightness,
            modes: modes.split(',').map(Into::into).collect(),
        })
    }
}

pub fn folder() -> Res<PathBuf> {
    Ok(PathBuf::from(std::env::var("LOCALAPPDATA")?).join("PhoneCam"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_as_text() {
        let mut s = Settings {
            camera: "2".into(),
            size: "1920x1080@30".into(),
            hevc: true,
            mbps: 20,
            torch: true,
            zoom: 1.5,
            brightness: -3,
            view: View {
                turns: 3,
                mirror: true,
                crop: [1, 2, 3, 4],
                aspect: Some((4, 5)),
            },
            address: "10.0.0.2".into(),
            link: Link::Cable,
            preview: false,
            webcam: true,
            theme: Theme::Light,
            tested: Some((58.5, "X, 720p".into())),
            ..Default::default()
        };
        let back = Settings::from_text(&s.to_text());
        s.torch = false;
        assert_eq!(back, s);
        let odd = Settings::from_text(
            "zoom=NaN\nmbps=999\ncrop=99,x\nturns=9\naspect=1:0\ntheme=x\nnonsense",
        );
        assert_eq!((odd.zoom, odd.mbps, odd.view.turns), (1.0, 50, 1));
        assert_eq!(odd.view.crop, [45, 0, 0, 0]);
        assert_eq!(odd.view.aspect, None);
        assert_eq!(odd.theme, Theme::System);
    }

    #[test]
    fn obs_can_only_ask_for_what_the_phone_can_do() {
        let info = PhoneInfo::parse(
            "camera=0;Back camera;1;1.0;8.0;-20;20;1280x720@30\n\
             camera=1;Front camera;0;1;4;0;0;1280x720@30",
        );
        let mut s = Settings::default();
        s.view.crop = [10, 0, 0, 0];
        for line in ["zoom=99", "brightness=-7", "torch=1", "size=1280x720@30"] {
            s.ask(line, &info);
        }
        assert_eq!((s.zoom, s.brightness), (8.0, -7));
        assert!(!s.torch, "a new size starts the camera again");
        s.ask("turns=2", &info);
        assert_eq!((s.view.turns, s.view.crop), (2, [0, 10, 0, 0]));
        s.ask("mirror=1", &info);
        s.ask("mirror=1", &info);
        assert_eq!((s.view.mirror, s.view.crop), (true, [10, 0, 0, 0]));
        s.ask("aspect=9:16", &info);
        assert_eq!(s.view.aspect, Some((9, 16)));
        let before = s.clone();
        for line in [
            "zoom=NaN",
            "size=9x9@9",
            "camera=7",
            "turns=9",
            "address=1.2.3.4",
            "webcam=1",
            "zoom",
        ] {
            s.ask(line, &info);
        }
        assert_eq!(s, before);
        s.ask("camera=1", &info);
        assert_eq!((s.zoom, s.brightness), (1.0, 0));
    }

    #[test]
    fn phone_lines_are_checked() {
        let info = PhoneInfo::parse(
            "phone=SM-A217F\nhevc=1\ncamera=0;Back camera;1;1.0;8.0;-20;20;1280x720@30,1920x1080@30\n\
             camera=9;Bad;0;NaN;8.0;-20;20;1280x720@30\ncamera=1;Front camera;0;1;8;0;0;1280x720@30\n\
             now=1280x720@30 preview H.264\nerror=",
        );
        assert_eq!(info.cameras.len(), 2);
        assert_eq!(info.camera("1").unwrap().name, "Front camera");
        assert_eq!(info.camera("gone").unwrap().modes.len(), 2);
        assert!(PhoneInfo::parse("").camera("").is_none());
    }

    #[test]
    fn turning_mirroring_and_cropping() {
        let at = |view: View, x: f32, y: f32| {
            let (size, rows) = view.map(1280, 720);
            let [sx, sy] = rows.map(|r| r[0] * x + r[1] * y + r[2]);
            (size, (sx, sy))
        };
        let view = |turns, mirror, crop| View {
            turns,
            mirror,
            crop,
            aspect: None,
        };
        let none = [0; 4];
        // The output's top-left pixel comes from the corner that a clockwise turn puts there.
        assert_eq!(
            at(view(0, false, none), 0.5, 0.5),
            ((1280, 720), (0.5, 0.5))
        );
        assert_eq!(
            at(view(1, false, none), 0.5, 0.5),
            ((720, 1280), (0.5, 719.5))
        );
        assert_eq!(
            at(view(2, false, none), 0.5, 0.5),
            ((1280, 720), (1279.5, 719.5))
        );
        assert_eq!(
            at(view(3, false, none), 0.5, 0.5),
            ((720, 1280), (1279.5, 0.5))
        );
        assert_eq!(
            at(view(0, true, none), 0.5, 0.5),
            ((1280, 720), (1279.5, 0.5))
        );
        assert_eq!(at(view(1, true, none), 0.5, 0.5), ((720, 1280), (0.5, 0.5)));
        // 10% off the left: 128 pixels, on the side the user sees as left.
        let left = [10, 0, 0, 0];
        assert_eq!(
            at(view(0, false, left), 0.5, 0.5),
            ((1152, 720), (128.5, 0.5))
        );
        assert_eq!(
            at(view(0, true, left), 0.5, 0.5),
            ((1152, 720), (1151.5, 0.5))
        );
        assert_eq!(at(view(2, false, [0, 0, 0, 45]), 0.5, 0.5).0, (1280, 396));
    }

    #[test]
    fn shapes_are_cut_from_the_middle() {
        let at = |turns, mirror, crop, aspect| {
            let aspect = Some(aspect);
            let (size, rows) = View {
                turns,
                mirror,
                crop,
                aspect,
            }
            .map(1280, 720);
            (size, rows.map(|r| (r[0] + r[1]) * 0.5 + r[2]))
        };
        let none = [0; 4];
        assert_eq!(at(0, false, none, (16, 9)), ((1280, 720), [0.5, 0.5]));
        assert_eq!(at(0, false, none, (1, 1)), ((720, 720), [280.5, 0.5]));
        assert_eq!(at(0, true, none, (1, 1)), ((720, 720), [999.5, 0.5]));
        assert_eq!(at(0, false, none, (9, 16)), ((404, 720), [438.5, 0.5]));
        assert_eq!(at(0, false, none, (21, 9)), ((1280, 548), [0.5, 86.5]));
        // Turned upright, a tall shape uses the whole picture.
        assert_eq!(at(1, false, none, (9, 16)).0, (720, 1280));
        // Cropping one side moves the shape to the other.
        assert_eq!(
            at(0, false, [40, 0, 0, 0], (1, 1)),
            ((720, 720), [536.5, 0.5])
        );
    }
}
