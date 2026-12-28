//! Everything inside the window: the picture, the deck under it, the panels at its sides and the
//! messages over it.

use crate::Res;
use crate::engine::{About, Engine, Lost, Speed, Status, TEST_SECONDS, Test, Webcam};
use crate::icons;
use crate::look::{self, Button, Kind, Lens, Mark, Parts};
use crate::net;
use crate::phones::{self, pairing_text};
use crate::settings::{ASPECTS, LINKS, Link, MAX_CROP, Settings, THEMES, View, turn};
use crate::toasts::{Act, Message, Toasts};
use crate::webcam::{MISSING, NEEDS_11};
use egui::emath::GuiRounding as _;
use egui::{
    Align2, Color32, CursorIcon, EventFilter, Key, Rect, Sense, Stroke, StrokeKind, TextureId, Ui,
    UiBuilder, Vec2, WidgetInfo, WidgetType, pos2, vec2,
};
use std::sync::Arc;
use std::sync::atomic::Ordering::*;

const DECK: f32 = 72.0;
const SIDE: f32 = 336.0;

/// The newest pictures and their sizes: as everyone gets it, and before the cut.
#[derive(Default, Clone, Copy)]
pub struct Pictures {
    pub cut: Option<(TextureId, Vec2)>,
    pub whole: Option<(TextureId, Vec2)>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sheet {
    Delay,
    Frame,
    Image,
    Quality,
    Outputs,
    Link,
    Settings,
    Phones,
}

/// What the user is asked before it is done.
#[derive(Clone, Copy, PartialEq)]
pub enum Ask {
    ForgetAll,
    Forget(phonecam_core::crypto::Key),
}

pub struct Panel {
    pub engine: Arc<Engine>,
    pub toasts: Toasts,
    pub open: Option<Sheet>,
    /// The panel that is on its way out.
    last: Option<Sheet>,
    pub pairing: bool,
    /// Shows how to pair with a cable, instead of the code.
    pub by_cable: bool,
    /// No phone is paired, so there is nothing to go back to.
    first: bool,
    /// Asks once more before phones are forgotten.
    pub ask: Option<Ask>,
    /// How the last phone was connected, to say when that changes.
    last_by_cable: Option<bool>,
    /// As of the last drawing.
    seen: Status,
    /// The edges while one is being dragged.
    crop: Option<[u8; 4]>,
    /// The user switched the webcam on, so its result is worth a message.
    wants_webcam: bool,
    /// What the user asked for: to allow the phone's internet, or to block it.
    wants_internet: Option<bool>,
    /// The code for the next phone, and the key in it.
    code: (phonecam_core::crypto::Key, qrcode::QrCode),
}

impl Panel {
    pub fn new(engine: Arc<Engine>, first: bool, still: bool) -> Res<Self> {
        let code = new_code(&engine)?;
        let mut toasts = Toasts::default();
        toasts.still = still;
        Ok(Self {
            engine,
            toasts,
            open: None,
            last: None,
            pairing: first,
            by_cable: false,
            first,
            ask: None,
            last_by_cable: None,
            seen: Status::default(),
            crop: None,
            wants_webcam: false,
            wants_internet: None,
            code,
        })
    }

    /// The window's title says which phone is connected.
    pub fn title(&self) -> String {
        let s = &self.seen;
        if s.phone.is_none() || s.info.name.is_empty() {
            return crate::ui::TITLE.into();
        }
        let by = if s.cable.is_some() { "cable" } else { "Wi-Fi" };
        format!("{}, {by} – {}", s.info.name, crate::ui::TITLE)
    }

    pub fn show(&mut self, ui: &mut Ui, pictures: Pictures) {
        let status = self.engine.status.lock().unwrap().clone();
        let before = self.engine.settings.lock().unwrap().clone();
        let mut s = before.clone();
        let now = ui.input(|i| i.time);
        if status.who.is_some() && status.who != self.seen.who {
            self.arrived(&status, now);
        }
        self.engine.wants_new.store(self.pairing, Relaxed);
        self.news(&status, now);
        let live = pictures.cut.is_some() && !self.pairing && !status.moving;
        // A panel closes when what it changes is gone.
        let usable = |sheet| match sheet {
            Sheet::Frame => live,
            Sheet::Image | Sheet::Quality => !status.info.cameras.is_empty(),
            _ => true,
        };
        if self.open.is_some_and(|sheet| !usable(sheet)) {
            self.switch_to(None);
        }
        if self.ask.is_none()
            && !egui::Popup::is_any_open(ui.ctx())
            && ui.input(|i| i.key_pressed(Key::Escape))
        {
            if self.open.is_some() {
                self.switch_to(None);
            } else if self.pairing && !self.first {
                self.pairing = false;
            }
        }

        let l = look::look(ui);
        let all = ui.max_rect();
        let (area, deck) = all.split_top_bottom_at_y(all.bottom() - DECK);
        ui.painter().rect_filled(area, 0, l.field);
        ui.painter().rect_filled(deck, 0, l.surface);
        // The picture moves over at once; only the panel itself slides in.
        let mut free = area;
        match self.open {
            Some(Sheet::Delay) => free.min.x += SIDE,
            Some(_) => free.max.x -= SIDE,
            None => {}
        }
        self.middle(ui, free, &status, &mut s, pictures);
        for sheet in [self.last, self.open].into_iter().flatten() {
            self.sheet(ui, area, sheet, &status, &mut s);
        }
        self.deck(ui, deck, &status, &s, &usable);
        let mut over = area;
        if !matches!(self.open, None | Some(Sheet::Delay)) {
            over.max.x -= SIDE;
        }
        if let Some(act) = self.toasts.show(ui, over) {
            self.act(ui, act, &status, now);
        }
        if let Some(ask) = self.ask {
            self.question(ui, ask, &status, now);
        }

        if s != before {
            if s.webcam != before.webcam {
                self.wants_webcam = s.webcam;
            }
            // Only what was changed here: a delay test may have ended meanwhile.
            s.tested = self.engine.settings.lock().unwrap().tested.clone();
            let link = (s.link != before.link).then_some(s.link);
            *self.engine.settings.lock().unwrap() = s;
            if let Some(link) = link {
                self.engine.use_link(link);
            }
            ui.ctx().request_repaint(); // the panels show the old values
        }
        let whole = self.open == Some(Sheet::Frame);
        self.engine.want_whole.store(whole, Relaxed);
        self.seen = status;
    }

    fn switch_to(&mut self, sheet: Option<Sheet>) {
        let left = |s: Option<Sheet>| s == Some(Sheet::Delay);
        // One that takes the place of another needs no way out.
        let covered = sheet.is_some() && left(sheet) == left(self.open);
        self.last = self.open.filter(|_| !covered);
        self.open = sheet;
        self.crop = None;
    }

    /// A phone connected.
    fn arrived(&mut self, status: &Status, now: f64) {
        let fresh = new_code(&self.engine);
        if let Ok(code) = fresh
            && code.0 != self.code.0
        {
            self.code = code; // the old one is used up
            let text = "It connects by itself from now on.";
            let message = Message::new(Mark::Ok, "The phone is paired", text);
            self.toasts.put("paired", message, now);
            self.last_by_cable = None;
        }
        (self.pairing, self.first) = (false, false);
        let cable = status.cable.is_some();
        let message = match (self.last_by_cable, cable) {
            (Some(false), true) => Some(Message::new(
                Mark::Ok,
                "Now on the cable",
                match self.engine.settings.lock().unwrap().link {
                    Link::Cable => "PhoneCam uses only the cable now.",
                    _ => "If you unplug it, PhoneCam goes back to Wi-Fi.",
                },
            )),
            (Some(true), false) => Some(Message::new(
                Mark::Note,
                "Back on Wi-Fi",
                "The cable isn't used any more.",
            )),
            _ => None,
        };
        if let Some(message) = message {
            self.toasts.put("way", message, now);
        }
        self.last_by_cable = Some(cable);
    }

    // Messages

    /// Turns what changed since the last drawing into messages.
    fn news(&mut self, status: &Status, now: f64) {
        let seen = std::mem::take(&mut self.seen);
        let t = &mut self.toasts;
        if status.problem != seen.problem {
            match &status.problem {
                Some((about, details)) => t.put("problem", problem(*about, details), now),
                None => t.drop("problem", now),
            }
        }
        if status.info.error != seen.info.error {
            match refused(&status.info.error) {
                Some(message) => t.put("refused", message, now),
                None => t.drop("refused", now),
            }
        }
        // Plugged in while on Wi-Fi: the user may not know what the cable is good for.
        let link = self.engine.settings.lock().unwrap().link;
        let offer = |s: &Status| can_move(s) && link != Link::Wifi && !s.moving;
        if offer(status) != offer(&seen) {
            if offer(status) {
                let text = "The cable is steadier than Wi-Fi. The picture stops for a few seconds.";
                let message = Message::new(Mark::Note, "The phone is plugged in", text);
                t.put("plugged", message.with("Use the cable", Act::UseCable), now);
            } else {
                t.drop("plugged", now);
            }
        }
        if status.webcam != seen.webcam {
            match &status.webcam {
                Webcam::Failed(why) => {
                    let known = [NEEDS_11, MISSING].contains(&why.as_str());
                    let text = if known {
                        why
                    } else {
                        "OBS still gets the picture."
                    };
                    let title = "The Windows webcam didn't start";
                    let message = Message::new(Mark::Error, title, text);
                    t.put("webcam", message.with("Try again", Act::RetryWebcam), now);
                }
                Webcam::Starting if self.wants_webcam => {
                    let message = Message::new(Mark::Busy, "Starting the webcam…", "");
                    t.put("webcam", message, now);
                }
                Webcam::On if self.wants_webcam => {
                    self.wants_webcam = false;
                    let text = "Choose PhoneCam as the camera in Zoom or Teams.";
                    let message = Message::new(Mark::Ok, "The webcam is on", text);
                    t.put("webcam", message, now);
                }
                Webcam::Starting | Webcam::On => {}
                Webcam::Off => t.drop("webcam", now),
            }
        }
        match &status.test {
            Test::Running(since) => {
                let passed = since.elapsed().as_secs().min(TEST_SECONDS);
                let text = match TEST_SECONDS - passed {
                    0 => "Working out the result.".into(),
                    1 => "1 second left. Esc stops.".into(),
                    left => format!("{left} seconds left. Esc stops."),
                };
                let mut message = Message::new(Mark::Film, "Point the phone at the pattern", text);
                message.steps = Some((passed, TEST_SECONDS));
                t.put("test", message.with("Stop", Act::StopTest), now);
            }
            test if *test != seen.test => match test {
                Test::Done(result) => t.put("test", tested(result), now),
                _ => t.drop("test", now),
            },
            _ => {}
        }
        // The cable's internet: a warning, then the user's choice and what came of it.
        let open = |s: &Status| s.cable.map(|c| c.internet);
        if let Some(allow) = self.wants_internet {
            if !status.asking {
                self.wants_internet = None;
                if open(status) == Some(allow) {
                    let (title, text) = if allow {
                        ("Windows can use the phone's internet again", "")
                    } else {
                        let text = "The cable carries only video.";
                        ("The phone's internet is blocked", text)
                    };
                    t.put("internet", Message::new(Mark::Ok, title, text), now);
                } else {
                    t.drop("internet", now); // the problem says why
                }
            }
        } else if open(status) != open(&seen) {
            if open(status) == Some(true) {
                let title = "Windows can use this phone's internet";
                let text = "Other programs may use your mobile data over the cable.";
                let message = Message::new(Mark::Caution, title, text);
                t.put(
                    "internet",
                    message.with("Block it…", Act::BlockInternet),
                    now,
                );
            } else {
                t.drop("internet", now);
            }
        }
    }

    fn act(&mut self, ui: &Ui, act: Act, status: &Status, now: f64) {
        match act {
            Act::RetryWebcam => {
                self.wants_webcam = true;
                self.engine.retry_webcam.store(true, SeqCst);
            }
            Act::BlockInternet => self.internet(status, false, now),
            Act::UseCable => self.engine.move_to_cable(true),
            Act::StopTest => self.engine.stop_test.store(true, SeqCst),
            Act::Copy(text) => {
                ui.copy_text(text);
                self.toasts
                    .put("copied", Message::new(Mark::Ok, "Details copied", ""), now);
            }
        }
    }

    fn internet(&mut self, status: &Status, allow: bool, now: f64) {
        let Some(cable) = status.cable else { return };
        self.wants_internet = Some(allow);
        self.engine.allow_internet(cable, allow);
        let title = if allow {
            "Allowing the phone's internet…"
        } else {
            "Blocking the phone's internet…"
        };
        let text = "Choose Yes when Windows asks.";
        self.toasts
            .put("internet", Message::new(Mark::Busy, title, text), now);
    }

    // The middle

    fn middle(&mut self, ui: &mut Ui, area: Rect, status: &Status, s: &mut Settings, p: Pictures) {
        if let Some(name) = &status.meets {
            return self.meet(ui, area, name, status.pairing);
        }
        if self.pairing {
            return self.code(ui, area, status);
        }
        let still = self.toasts.still;
        if status.moving {
            let text = "The setting is open on the phone. Turn it on there, then go back to \
                        PhoneCam.";
            let title = "Turn on USB tethering";
            if blank(ui, area, still, Lens::Search, title, text, "Stay on Wi-Fi") {
                self.engine.move_to_cable(false);
            }
            return;
        }
        let network = matches!(status.problem, Some((About::Network, _)));
        if status.phone.is_none() {
            let mut button = "";
            let (lens, title, text) = if network {
                let text = "PhoneCam tries again every second.";
                (Lens::Error, "No picture", text)
            } else {
                match (status.lost, s.link) {
                    (Lost::No | Lost::Phone, Link::Cable) => {
                        button = "Use Wi-Fi too";
                        (
                            Lens::Search,
                            "Waiting for the cable",
                            "You chose to use only the cable. Plug the phone in and turn on USB \
                             tethering.",
                        )
                    }
                    (Lost::No | Lost::Phone, Link::Wifi) => {
                        button = "Use a cable too";
                        (
                            Lens::Search,
                            "Looking for your phone",
                            "You chose to use only Wi-Fi. Open PhoneCam on the phone, on the \
                             same Wi-Fi.",
                        )
                    }
                    (Lost::No, _) => (
                        Lens::Search,
                        "Looking for your phone",
                        "Open PhoneCam on it. Use the same Wi-Fi, or a cable with USB tethering \
                         on. It connects by itself.",
                    ),
                    (Lost::Phone, _) => (
                        Lens::Search,
                        "The phone disconnected",
                        "Looking for it again. Check that PhoneCam is open on it and that the \
                         cable or Wi-Fi is connected.",
                    ),
                    (Lost::Camera, _) => (
                        Lens::Caution,
                        "The phone's camera stopped",
                        "Another app on the phone may be using it. The phone shows what to do.",
                    ),
                }
            };
            if blank(ui, area, still, lens, title, text, button) {
                s.link = Link::Auto;
            }
        } else if !s.preview {
            let text = "OBS and the webcam still get the picture.";
            let title = "The preview is off";
            if blank(ui, area, still, Lens::On, title, text, "Show the preview") {
                s.preview = true;
            }
        } else if let Some(picture) = p.cut {
            let whole = p.whole.filter(|_| self.open == Some(Sheet::Frame));
            self.picture(
                ui,
                area,
                whole.unwrap_or(picture),
                whole.is_some(),
                &mut s.view,
            );
        } else if status.speed.is_some() {
            // Two graphics cards: the video is on the other one.
            let text = "OBS and the webcam still get the picture.";
            let title = "The picture can't be shown here";
            blank(ui, area, still, Lens::On, title, text, "");
        } else {
            let text = "This takes about a second.";
            blank(
                ui,
                area,
                still,
                Lens::Ready,
                "Starting the camera",
                text,
                "",
            );
        }
    }

    fn picture(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        (texture, size): (TextureId, Vec2),
        cutting: bool,
        view: &mut View,
    ) {
        let room = area.shrink(if self.open.is_some() { 20.0 } else { 0.0 });
        let scale = (room.size() / size).min_elem().max(0.0);
        // On whole pixels, or a thin line shows along the edges.
        let rect = Rect::from_center_size(room.center(), size * scale)
            .round_to_pixels(ui.pixels_per_point());
        let r = ui.interact(area, ui.id().with("picture"), Sense::CLICK);
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Image, true, "The phone's picture"));
        let every = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        ui.painter().image(texture, rect, every, Color32::WHITE);
        if r.clicked() {
            self.switch_to(None);
        }
        if cutting {
            self.edges(ui, rect, size, view);
        }
    }

    /// The part that is kept, with an edge to drag at each side.
    fn edges(&mut self, ui: &mut Ui, rect: Rect, size: Vec2, view: &mut View) {
        let mut shown = *view;
        shown.crop = self.crop.unwrap_or(view.crop);
        let (x, y, w, h) = shown.cut(size.x as u32, size.y as u32);
        let k = rect.size() / size;
        let kept = Rect::from_min_size(
            rect.min + vec2(x as f32, y as f32) * k,
            vec2(w as f32, h as f32) * k,
        );
        let p = ui.painter().clone();
        for part in [
            Rect::from_min_max(rect.min, pos2(rect.right(), kept.top())),
            Rect::from_min_max(pos2(rect.left(), kept.bottom()), rect.max),
            Rect::from_min_max(pos2(rect.left(), kept.top()), kept.left_bottom()),
            Rect::from_min_max(kept.right_top(), pos2(rect.right(), kept.bottom())),
        ] {
            p.rect_filled(part, 0, look::SHADE);
        }
        let thin = Stroke::new(1.0, Color32::from_white_alpha(102));
        for third in [1.0 / 3.0, 2.0 / 3.0] {
            p.vline(kept.left() + kept.width() * third, kept.y_range(), thin);
            p.hline(kept.x_range(), kept.top() + kept.height() * third, thin);
        }
        let line = Stroke::new(2.0, Color32::WHITE);
        p.rect_stroke(kept, 0, line, StrokeKind::Middle);

        let mut done = false;
        for (i, name) in ["Left edge", "Right edge", "Top edge", "Bottom edge"]
            .into_iter()
            .enumerate()
        {
            let across = i < 2;
            let at = [
                kept.left_center(),
                kept.right_center(),
                kept.center_top(),
                kept.center_bottom(),
            ][i];
            let (grab, body) = if across {
                (vec2(28.0, kept.height()), vec2(6.0, 44.0))
            } else {
                (vec2(kept.width(), 28.0), vec2(44.0, 6.0))
            };
            let id = ui.id().with(name);
            let area = Rect::from_center_size(at, grab);
            let r = ui.interact(area, id, Sense::click_and_drag());
            let way = if i % 2 == 0 { 1.0 } else { -1.0 };
            if r.dragged() {
                // From where the drag began, so nothing is lost to rounding.
                let moved = r.total_drag_delta().unwrap_or_default();
                let part = if across {
                    moved.x / rect.width()
                } else {
                    moved.y / rect.height()
                };
                let crop = self.crop.get_or_insert(view.crop);
                let value = view.crop[i] as f32 + way * part * 100.0;
                crop[i] = value.round().clamp(0.0, MAX_CROP as f32) as u8;
            }
            done |= r.drag_stopped();
            if r.has_focus() {
                let keys = EventFilter {
                    horizontal_arrows: across,
                    vertical_arrows: !across,
                    ..Default::default()
                };
                ui.memory_mut(|m| m.set_focus_lock_filter(id, keys));
                let (less, more) = if across {
                    (Key::ArrowLeft, Key::ArrowRight)
                } else {
                    (Key::ArrowUp, Key::ArrowDown)
                };
                let count = |key| ui.input(|i| i.num_presses(key)) as f32;
                let value = view.crop[i] as f32 + way * (count(more) - count(less));
                view.crop[i] = value.clamp(0.0, MAX_CROP as f32) as u8;
                let ring = Rect::from_center_size(at, body).expand(5.0);
                p.rect_filled(ring, 8, look::look(ui).accent);
            }
            r.widget_info(|| WidgetInfo::slider(true, shown.crop[i] as f64, name));
            let grown = if r.is_pointer_button_down_on() {
                1.25
            } else {
                1.0
            };
            let body = Rect::from_center_size(at, body * grown);
            p.rect_filled(body.expand(1.0), 4, Color32::from_black_alpha(119));
            p.rect_filled(body, 3, Color32::WHITE);
            r.on_hover_and_drag_cursor(if across {
                CursorIcon::ResizeHorizontal
            } else {
                CursorIcon::ResizeVertical
            });
        }
        // Everyone gets the new cut when the edge is let go, not at every step on the way.
        if done && let Some(crop) = self.crop.take() {
            view.crop = crop;
        }
    }

    /// The two ways to pair a phone.
    fn code(&mut self, ui: &mut Ui, area: Rect, status: &Status) {
        let l = look::look(ui);
        let now = if self.by_cable {
            look::clock(ui, self.toasts.still)
        } else {
            0.0
        };
        let (mut ui, rect) = card(ui, area);
        ui.horizontal_centered(|ui| {
            if self.by_cable {
                lens_box(ui, Lens::Search, now);
            } else {
                draw_code(ui, &self.code.1);
            }
            ui.add_space(36.0);
            ui.vertical(|ui| {
                ui.set_width(300.0);
                ui.add_space((rect.height() - 320.0).max(0.0) / 2.0);
                look::text(ui, "Connect your phone", look::semi(28.0), l.text, 32.0);
                ui.add_space(14.0);
                let ways = ["Scan a code", "Use a cable"];
                if let Some(i) = look::choice(ui, &ways, self.by_cable as usize) {
                    self.by_cable = i == 1;
                    self.engine.declined.store(false, SeqCst);
                }
                ui.add_space(16.0);
                let steps = match self.by_cable {
                    false => [
                        "Open PhoneCam on the phone.",
                        "Tap Scan the code.",
                        "Point it at this code.",
                    ],
                    true => [
                        "Plug the phone into this PC.",
                        "On the phone, open PhoneCam and tap Use a cable.",
                        "Turn on USB tethering there.",
                    ],
                };
                for (i, step) in steps.into_iter().enumerate() {
                    let done = self.by_cable && i == 0 && status.plugged;
                    ui.horizontal_top(|ui| {
                        let (rect, _) = ui.allocate_exact_size(vec2(18.0, 20.0), Sense::hover());
                        let p = ui.painter();
                        if done {
                            let at = rect.left_center() + vec2(5.0, 0.0);
                            look::mark(p, at, 14.0, Mark::Ok, l.success.mark, l.field, 0.0);
                        } else {
                            let number = (i + 1).to_string();
                            let (at, font) = (rect.left_center(), look::semi(15.0));
                            p.text(at, Align2::LEFT_CENTER, number, font, l.accent);
                        }
                        let ink = if done { l.text2 } else { l.text };
                        look::text(ui, step, look::regular(15.0), ink, 20.0);
                    });
                    ui.add_space(8.0);
                }
                ui.add_space(8.0);
                look::fine(
                    ui,
                    if self.by_cable {
                        "No code needed: only this PC and your phone are on the cable. Some \
                         cables can only charge. If nothing happens, try another one."
                    } else {
                        "Keep the code private. A device that has it can receive your phone's \
                         camera."
                    },
                );
                if !self.first {
                    ui.add_space(12.0);
                    if look::button(ui, Kind::Plain, "Close").clicked() {
                        self.pairing = false;
                    }
                }
            });
        });
    }

    /// An unpaired phone is on the cable: only the user can say that it belongs here.
    fn meet(&mut self, ui: &mut Ui, area: Rect, name: &str, busy: bool) {
        let l = look::look(ui);
        let (mut ui, rect) = card(ui, area);
        ui.horizontal_centered(|ui| {
            lens_box(ui, Lens::Ready, 0.0);
            ui.add_space(36.0);
            ui.vertical(|ui| {
                ui.set_width(300.0);
                ui.add_space((rect.height() - 180.0).max(0.0) / 2.0);
                let name = if name.is_empty() { "A phone" } else { name };
                let title = format!("{name} is on the cable");
                look::text(ui, &title, look::semi(28.0), l.text, 32.0);
                ui.add_space(12.0);
                let text = "Pair it with this PC? It can then connect over Wi-Fi too, without a \
                            code.";
                look::text(ui, text, look::regular(15.0), l.text2, 23.0);
                ui.add_space(20.0);
                ui.add_enabled_ui(!busy, |ui| {
                    ui.horizontal(|ui| {
                        let yes = if busy {
                            "Pairing…"
                        } else {
                            "Pair this phone"
                        };
                        if look::button(ui, Kind::Main, yes).clicked() {
                            self.engine.pair(true);
                        }
                        if look::button(ui, Kind::Bare, "Not now").clicked() {
                            self.engine.pair(false);
                            (self.pairing, self.by_cable) = (self.first, false);
                        }
                    });
                });
            });
        });
    }

    // The deck

    fn deck(
        &mut self,
        ui: &mut Ui,
        deck: Rect,
        status: &Status,
        s: &Settings,
        usable: &dyn Fn(Sheet) -> bool,
    ) {
        let l = look::look(ui);
        let mid = deck.center().y;
        let tested = verified(status, s);
        let reading = status.speed.as_ref().map(Reading::new);

        let read = Rect::from_min_size(pos2(deck.left() + 10.0, mid - 27.0), vec2(292.0, 54.0));
        let open = self.open == Some(Sheet::Delay);
        let name = match &reading {
            Some(r) => format!("Delay: {:.0} ms. Show details", r.sum),
            None => "Delay: not measured. Show details".into(),
        };
        let (r, _, ink) = look::tool(ui, read, &name, open, false);
        if r.clicked() {
            self.switch_to((!open).then_some(Sheet::Delay));
        }
        let p = ui.painter();
        let sum = reading.as_ref().map(|r| r.sum);
        let ink = if sum.is_some() { ink } else { l.off };
        look::number(p, pos2(read.left() + 10.0, mid + 10.0), sum, 30.0, ink);
        let left = read.left() + 112.0;
        let lines = Rect::from_min_size(pos2(left, mid - 21.0), vec2(170.0, 24.0));
        let behind = if open { l.on_pick } else { l.text2 };
        let back = if open {
            Color32::TRANSPARENT
        } else {
            l.surface
        };
        let parts = reading.as_ref().map(|r| &r.parts);
        look::delay(p, lines, parts, 1.8, l, back);
        let (mark, words) = match &reading {
            None => (None, "No picture yet".into()),
            Some(r) if r.missing.is_some() => (None, r.missing.unwrap().into()),
            Some(_) if tested.is_some_and(|ms| ms <= 60.0) => {
                (Some(Mark::Ok), "Verified, under 60 ms".into())
            }
            Some(r) if r.sum > 60.0 => {
                let over = format!("{:.0} ms over the limit", r.sum - 60.0);
                (Some(Mark::Caution), over)
            }
            Some(_) if tested.is_some() => (None, "Under 60 ms, but not when filmed".into()),
            Some(_) => (None, "Under 60 ms, not tested".to_string()),
        };
        let mut x = left;
        let line = mid + 15.0;
        if let Some(mark) = mark {
            let colour = look::tone_of(l, mark).mark;
            look::mark(p, pos2(x + 6.0, line), 12.0, mark, colour, l.surface, 0.0);
            x += 17.0;
        }
        let font = look::regular(12.0);
        p.text(pos2(x, line), Align2::LEFT_CENTER, words, font, behind);

        // In the middle, or as near to it as the reading allows.
        let tools = [
            (Sheet::Frame, icons::FRAME, "Frame"),
            (Sheet::Image, icons::IMAGE, "Image"),
            (Sheet::Quality, icons::QUALITY, "Quality"),
            (Sheet::Settings, icons::SETUP, "Settings"),
        ];
        let narrow = deck.width() < 960.0;
        let step = if narrow { 72.0 } else { 80.0 };
        let mut x = (deck.center().x - 158.0).max(read.right() + 8.0);
        if narrow {
            x = read.right() + 8.0;
        }
        for (sheet, icon, name) in tools {
            let rect = Rect::from_min_size(pos2(x, mid - 27.0), vec2(step - 4.0, 54.0));
            x += step;
            let open = self.open == Some(sheet) || (self.open, sheet) == PHONES;
            let part = UiBuilder::new().id_salt(name).max_rect(rect);
            let mut part = ui.new_child(part);
            if !usable(sheet) {
                part.disable();
            }
            let (r, rect, ink) = look::tool(&mut part, rect, name, open, true);
            let c = rect.center();
            let p = ui.painter();
            look::icon(p, c - vec2(0.0, 9.0), 20.0, icon, ink);
            let font = if open {
                look::semi(12.0)
            } else {
                look::regular(12.0)
            };
            p.text(c + vec2(0.0, 13.0), Align2::CENTER_CENTER, name, font, ink);
            if r.clicked() {
                self.switch_to((!open).then_some(sheet));
            }
        }

        let outs = Rect::from_min_size(
            pos2(deck.right() - 10.0 - 180.0, mid - 20.0),
            vec2(180.0, 40.0),
        );
        // How the phone is connected. Only the icon where there is no room for the word.
        let by = match (status.phone, status.cable) {
            (None, _) => (icons::PHONE, "Not connected"),
            (_, Some(_)) => (icons::CABLE, "Cable"),
            _ => (icons::WIFI, "Wi-Fi"),
        };
        let font = look::regular(13.0);
        let word = look::lay(ui, by.1, font, Color32::PLACEHOLDER, f32::INFINITY, 18.0);
        let wide = if narrow { 40.0 } else { 52.0 + word.size().x };
        let rect =
            Rect::from_min_size(pos2(outs.left() - 2.0 - wide, mid - 20.0), vec2(wide, 40.0));
        let open = self.open == Some(Sheet::Link);
        let name = format!("Connection: {}", by.1);
        let (r, rect, ink) = look::tool(ui, rect, &name, open, false);
        if r.clicked() {
            self.switch_to((!open).then_some(Sheet::Link));
        }
        let p = ui.painter();
        look::icon(p, pos2(rect.left() + 20.0, mid), 18.0, by.0, ink);
        if !narrow {
            p.galley(
                pos2(rect.left() + 38.0, mid - word.size().y / 2.0),
                word,
                ink,
            );
        }

        let open = self.open == Some(Sheet::Outputs);
        let marks = [obs_mark(status), webcam_mark(status)];
        let say = |m: Mark| match m {
            Mark::On => "on",
            Mark::Busy => "starting",
            Mark::Error => "failed",
            _ => "off",
        };
        let name = format!("OBS {}, webcam {}", say(marks[0]), say(marks[1]));
        let (r, rect, ink) = look::tool(ui, outs, &name, open, false);
        if r.clicked() {
            self.switch_to((!open).then_some(Sheet::Outputs));
        }
        let now = if marks.contains(&Mark::Busy) {
            look::clock(ui, self.toasts.still)
        } else {
            0.0
        };
        let p = ui.painter();
        for (mark, name, x) in [(marks[0], "OBS", 14.0), (marks[1], "Webcam", 84.0)] {
            let at = pos2(rect.left() + x + 8.0, mid);
            let colour = look::tone_of(l, mark).mark;
            look::mark(p, at, 16.0, mark, colour, l.surface, now);
            let at = at + vec2(16.0, 0.0);
            p.text(at, Align2::LEFT_CENTER, name, look::regular(13.0), ink);
        }
    }

    // Panels

    fn sheet(&mut self, ui: &mut Ui, area: Rect, sheet: Sheet, status: &Status, s: &mut Settings) {
        let l = look::look(ui);
        let here = self.open == Some(sheet);
        let time = if self.toasts.still { 0.0 } else { 0.18 };
        let id = ui.id().with(("sheet", sheet as u8));
        let ease = egui::emath::easing::cubic_out;
        let t = ui
            .ctx()
            .animate_bool_with_time_and_easing(id, here, time, ease);
        if t <= 0.0 && !here {
            self.last = None;
            return;
        }
        let left = sheet == Sheet::Delay;
        let mut rect = area;
        if left {
            rect.max.x = rect.min.x + SIDE;
        } else {
            rect.min.x = rect.max.x - SIDE;
        }
        let from = if left { -16.0 } else { 16.0 };
        let rect = rect.translate(vec2(from * (1.0 - t), 0.0));
        let mut ui = ui.new_child(UiBuilder::new().id_salt(sheet as u8).max_rect(rect));
        ui.set_clip_rect(area);
        ui.set_opacity(t);
        if !here {
            ui.disable();
        }
        ui.painter().rect_filled(rect, 0, l.raised);
        // Clicks on it don't reach the picture.
        ui.interact(rect, id.with("back"), Sense::CLICK | Sense::DRAG);
        let mut ui = ui.new_child(UiBuilder::new().max_rect(rect));
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(&mut ui, |ui| {
                let frame = egui::Frame::new().inner_margin(egui::Margin {
                    left: 20,
                    right: 20,
                    top: 20,
                    bottom: 16,
                });
                frame.show(ui, |ui| {
                    ui.set_width(SIDE - 40.0);
                    match sheet {
                        Sheet::Delay => self.delay(ui, status, s),
                        Sheet::Frame => frame_sheet(ui, status, s),
                        Sheet::Image => image(ui, status, s),
                        Sheet::Quality => quality(ui, status, s),
                        Sheet::Outputs => outputs(ui, status, s),
                        Sheet::Link => self.link(ui, status, s),
                        Sheet::Settings => self.settings(ui, s),
                        Sheet::Phones => self.phones(ui, status),
                    }
                });
            });
    }

    fn delay(&mut self, ui: &mut Ui, status: &Status, s: &Settings) {
        let l = look::look(ui);
        look::heading(ui, "Delay from the camera to OBS");
        let reading = status.speed.as_ref().map(Reading::new);
        let Some(r) = reading else {
            let text = "Measuring starts with the first picture.";
            look::text(ui, text, look::regular(14.0), l.text2, 20.0);
            return;
        };
        let tested = verified(status, s);
        ui.horizontal(|ui| {
            ui.set_height(48.0);
            let (rect, _) = ui.allocate_exact_size(vec2(150.0, 48.0), Sense::hover());
            let at = pos2(rect.left(), rect.top() + 43.0);
            look::number(ui.painter(), at, Some(r.sum), 52.0, l.text);
            let end = egui::Layout::right_to_left(egui::Align::Center);
            ui.with_layout(end, |ui| match tested {
                Some(ms) if ms <= 60.0 => look::tag(ui, Some(Mark::Ok), "60 ms verified"),
                Some(ms) => {
                    let words = format!("{:.0} ms over", ms - 60.0);
                    look::tag(ui, Some(Mark::Caution), &words);
                }
                None if r.missing.is_some() => {}
                None if r.sum > 60.0 => {
                    let words = format!("{:.0} ms over", r.sum - 60.0);
                    look::tag(ui, Some(Mark::Caution), &words);
                }
                None => look::tag(ui, None, "Not tested"),
            });
        });
        ui.add_space(20.0);
        let size = vec2(ui.available_width(), 28.0);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        look::delay(ui.painter(), rect, Some(&r.parts), 3.0, l, l.raised);
        ui.add_space(12.0);
        for (i, name) in ["Phone", "Network", "This PC", "Waiting for OBS"]
            .into_iter()
            .enumerate()
        {
            let value = r.parts[i].map_or("Not known yet".into(), |v| format!("{v:.1} ms"));
            let size = vec2(ui.available_width(), 35.0);
            let (rect, line) = ui.allocate_exact_size(size, Sense::hover());
            line.widget_info(|| {
                WidgetInfo::labeled(WidgetType::Label, true, format!("{name}: {value}"))
            });
            let p = ui.painter();
            let mid = rect.center().y;
            let size = vec2(3.0, if i == 3 { 8.0 } else { 16.0 });
            let mark = Rect::from_center_size(pos2(rect.left() + 1.5, mid), size);
            p.rect_filled(mark, 1, look::part_colour(l, i));
            let at = pos2(rect.left() + 18.0, mid);
            p.text(at, Align2::LEFT_CENTER, name, look::regular(14.0), l.text);
            let at = pos2(rect.right(), mid);
            p.text(at, Align2::RIGHT_CENTER, value, look::semi(14.0), l.text);
            if i < 3 {
                p.hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, l.line));
            }
        }
        ui.add_space(8.0);
        let speed = status.speed.as_ref().unwrap();
        let mut more = format!(
            "{:.0} fps, {:.1} Mbit/s, {} lost.",
            speed.fps,
            speed.mbps,
            speed.dropped + speed.held
        );
        if let Some(ms) = speed.total_p95 {
            more = format!("95% of frames take {ms:.0} ms or less. {more}");
        }
        look::fine(ui, &more);
        look::rule(ui);
        let testing = matches!(status.test, Test::Running(_));
        let width = ui.available_width();
        ui.add_enabled_ui(!testing && speed.obs.is_some(), |ui| {
            let button = Button {
                text: "Test real delay",
                kind: Kind::Main,
                icon: Some(icons::TIMER),
                width,
            };
            if ui.add(button).clicked() {
                self.engine.test_delay();
            }
        });
        ui.add_space(12.0);
        look::fine(
            ui,
            if speed.obs.is_some() {
                "Films a pattern on your screen for 20 seconds. It catches delay that the phone's \
                 clock can miss."
            } else {
                "Add the source PhoneCam Live to a visible scene in OBS first."
            },
        );
    }

    fn settings(&mut self, ui: &mut Ui, s: &mut Settings) {
        let l = look::look(ui);
        look::heading(ui, "Settings");
        look::switch(
            ui,
            &mut s.preview,
            "Show the picture here",
            "OBS gets it either way.",
        );
        ui.add_space(16.0);
        look::text(ui, "Theme", look::regular(14.0), l.text, 20.0);
        ui.add_space(6.0);
        let current = THEMES.iter().position(|t| t.0 == s.theme).unwrap_or(0);
        if let Some(i) = look::choice(ui, &THEMES.map(|t| t.2), current) {
            s.theme = THEMES[i].0;
        }
        look::rule(ui);
        let button = Button {
            text: "Paired phones…",
            kind: Kind::Plain,
            icon: Some(icons::PHONE),
            width: ui.available_width(),
        };
        if ui.add(button).clicked() {
            self.switch_to(Some(Sheet::Phones));
        }
    }

    fn phones(&mut self, ui: &mut Ui, status: &Status) {
        let l = look::look(ui);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
        let back = Rect::from_min_size(rect.min - vec2(8.0, 0.0), Vec2::splat(32.0));
        if look::small(ui, back, icons::BACK, "Back to Settings") {
            self.switch_to(Some(Sheet::Settings));
        }
        let at = pos2(back.right() + 8.0, rect.center().y);
        let font = look::semi(19.0);
        ui.painter()
            .text(at, Align2::LEFT_CENTER, "Paired phones", font, l.text);
        ui.add_space(8.0);
        let mut list = self.engine.phones.lock().unwrap().list.clone();
        list.sort_by_key(|p| status.who != Some(p.key)); // the one in use is first
        if list.is_empty() {
            look::fine(ui, "No phone is paired yet.");
        }
        let now = phones::now();
        for (i, phone) in list.iter().enumerate() {
            let on = status.who == Some(phone.key);
            let by = if phone.cable { "cable" } else { "Wi-Fi" };
            let words = match phone.last {
                _ if on && status.cable.is_some() => "Connected now, over the cable".into(),
                _ if on => "Connected now, over Wi-Fi".into(),
                0 => "Not used since the update".into(),
                last => format!("{}, {by}", phones::day(last, now)),
            };
            let name = called(&phone.name);
            let rect = look::row(ui, icons::PHONE, name, &words, on, 38.0);
            let cross = pos2(rect.right() - 16.0, rect.center().y);
            let cross = Rect::from_center_size(cross, Vec2::splat(32.0));
            let remove =
                |ui: &mut Ui| look::small(ui, cross, icons::CLOSE, &format!("Remove {name}"));
            if ui.push_id(i, remove).inner {
                self.ask = Some(Ask::Forget(phone.key));
            }
            if i + 1 < list.len() {
                let line = Stroke::new(1.0, l.line);
                ui.painter().hline(rect.x_range(), rect.bottom(), line);
            }
        }
        ui.add_space(12.0);
        let width = ui.available_width();
        let pair = Button {
            text: "Pair a phone…",
            kind: Kind::Main,
            icon: Some(icons::SCAN),
            width,
        };
        if ui.add(pair).clicked() {
            (self.pairing, self.by_cable) = (true, false);
            self.engine.declined.store(false, SeqCst);
            self.switch_to(None);
        }
        if !list.is_empty() {
            ui.add_space(8.0);
            let forget = Button {
                text: "Forget all…",
                kind: Kind::Bare,
                icon: None,
                width,
            };
            if ui.add(forget).clicked() {
                self.ask = Some(Ask::ForgetAll);
            }
        }
    }

    fn link(&mut self, ui: &mut Ui, status: &Status, s: &mut Settings) {
        let l = look::look(ui);
        look::heading(ui, "Connection");
        let current = LINKS.iter().position(|k| k.0 == s.link).unwrap_or(0);
        if let Some(i) = look::choice(ui, &LINKS.map(|k| k.2), current) {
            s.link = LINKS[i].0;
        }
        ui.add_space(8.0);
        look::fine(
            ui,
            match s.link {
                Link::Auto => "Uses the cable when it can, otherwise Wi-Fi.",
                Link::Cable => "Uses only the cable, and waits if it isn't there.",
                Link::Wifi => "Uses only Wi-Fi, also when a cable is plugged in.",
            },
        );
        ui.add_space(4.0);
        let here = status.phone.is_some();
        let (cable, wifi) = (status.cable.is_some(), here && status.cable.is_none());
        let words = match s.link {
            _ if cable => "In use",
            Link::Wifi => "Not used",
            _ if status.info.plugged => "Plugged in. USB tethering is off.",
            _ if wifi => "Not plugged in",
            _ => "Looking for the phone",
        };
        let rect = look::row(ui, icons::CABLE, "Cable", words, cable, 0.0);
        let line = Stroke::new(1.0, l.line);
        ui.painter().hline(rect.x_range(), rect.bottom(), line);
        let words = match s.link {
            _ if wifi => "In use",
            Link::Cable => "Not used",
            _ if cable => "Takes over if you unplug the cable",
            _ => "Looking for the phone",
        };
        look::row(ui, icons::WIFI, "Wi-Fi", words, wifi, 0.0);
        if can_move(status) && !status.moving {
            ui.add_space(8.0);
            let button = Button {
                text: "Use the cable",
                kind: Kind::Main,
                icon: Some(icons::CABLE),
                width: ui.available_width(),
            };
            if ui.add(button).clicked() {
                // With only Wi-Fi allowed, the cable may work already. Then allowing it is enough.
                let works = s.link == Link::Wifi && !net::tethered(&net::networks()).is_empty();
                if s.link == Link::Wifi {
                    s.link = Link::Auto;
                }
                if !works {
                    self.engine.move_to_cable(true);
                }
            }
        }
        look::rule(ui);
        if let Some(cable) = status.cable {
            let mut blocked = !cable.internet;
            ui.add_enabled_ui(!status.asking, |ui| {
                let hint = "The cable carries only video. Windows asks for permission.";
                let r = look::switch(ui, &mut blocked, "Block the phone's internet", hint);
                if r.changed() {
                    let now = ui.input(|i| i.time);
                    self.internet(status, !blocked, now);
                }
            });
            ui.add_space(16.0);
        }
        let label = "Phone address, if it isn't found by itself";
        let label = look::text(ui, label, look::regular(14.0), l.text, 20.0);
        ui.add_space(6.0);
        let typed = s.address.trim();
        let wrong = !typed.is_empty() && typed.parse::<std::net::IpAddr>().is_err();
        ui.scope(|ui| {
            if wrong {
                let w = &mut ui.visuals_mut().widgets;
                for state in [&mut w.inactive, &mut w.hovered] {
                    state.bg_stroke = Stroke::new(2.0, l.error.mark);
                }
            }
            let hint = egui::RichText::new("for example 192.168.1.20").color(l.text2);
            ui.add(
                egui::TextEdit::singleline(&mut s.address)
                    .hint_text(hint)
                    .margin(egui::Margin::symmetric(12, 9))
                    .desired_width(f32::INFINITY)
                    .char_limit(45),
            )
            .labelled_by(label.id);
        });
        if wrong {
            ui.add_space(7.0);
            ui.horizontal_top(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                let at = rect.center() + vec2(0.0, 1.0);
                look::mark(
                    ui.painter(),
                    at,
                    16.0,
                    Mark::Error,
                    l.error.mark,
                    l.raised,
                    0.0,
                );
                let text = "Not complete. It has four numbers, like 192.168.1.20.";
                look::text(ui, text, look::semi(13.0), l.error.text, 19.0);
            });
        }
    }

    fn question(&mut self, ui: &mut Ui, ask: Ask, status: &Status, now: f64) {
        let l = look::look(ui);
        let name = match ask {
            Ask::ForgetAll => String::new(),
            Ask::Forget(key) => {
                let phones = self.engine.phones.lock().unwrap();
                let phone = phones.list.iter().find(|p| p.key == key);
                called(phone.map_or("", |p| &p.name)).into()
            }
        };
        let all = ask == Ask::ForgetAll;
        let fresh = ui.id().with("asked");
        let frame = egui::Frame::new()
            .fill(l.raised)
            .stroke(Stroke::new(1.0, l.line))
            .corner_radius(look::PANEL)
            .inner_margin(24);
        let modal = egui::Modal::new(ui.id().with("forget"))
            .backdrop_color(look::SHADE)
            .frame(frame)
            .show(ui.ctx(), |ui| {
                ui.set_width(352.0);
                let title = match all {
                    true => "Forget all paired phones?".into(),
                    false => format!("Remove {name}?"),
                };
                look::text(ui, &title, look::semi(19.0), l.text, 25.0);
                ui.add_space(8.0);
                let text = match all {
                    true => "Each one has to be paired again before it can connect.",
                    false => {
                        "It can't connect to this PC until you pair it again. Your other phones \
                         stay."
                    }
                };
                look::text(ui, text, look::regular(14.0), l.text2, 20.0);
                ui.add_space(22.0);
                let end = egui::Layout::right_to_left(egui::Align::Center);
                ui.allocate_ui_with_layout(vec2(352.0, 36.0), end, |ui| {
                    let keep =
                        look::button(ui, Kind::Main, if all { "Keep them" } else { "Keep it" });
                    // The safe answer has the focus.
                    if !ui.data(|d| d.get_temp(fresh).unwrap_or(false)) {
                        ui.data_mut(|d| d.insert_temp(fresh, true));
                        keep.request_focus();
                    }
                    let forget = look::button(
                        ui,
                        Kind::Risk,
                        if all { "Forget them" } else { "Remove it" },
                    );
                    (keep.clicked(), forget.clicked())
                })
                .inner
            });
        let (keep, forget) = modal.inner;
        if forget {
            self.forget(ask, &name, status, now);
        }
        if keep || forget || modal.should_close() {
            self.ask = None;
            ui.data_mut(|d| d.remove::<bool>(fresh));
        }
    }

    fn forget(&mut self, ask: Ask, name: &str, status: &Status, now: f64) {
        let which = match ask {
            Ask::ForgetAll => None,
            Ask::Forget(key) => Some(key),
        };
        let done = self.engine.forget(which).and_then(|()| {
            self.code = new_code(&self.engine)?;
            Ok(())
        });
        let message = match done {
            Ok(()) => {
                if which.is_none() || which == status.who {
                    self.last_by_cable = None;
                }
                if self.engine.phones.lock().unwrap().list.is_empty() {
                    (self.pairing, self.first) = (true, true);
                    self.switch_to(None);
                }
                let title = match which {
                    None => "All phones are forgotten".into(),
                    Some(_) => format!("{name} is removed"),
                };
                Message::new(Mark::Ok, title, "")
            }
            Err(e) => problem(About::Code, &e.to_string()),
        };
        self.toasts.put("forgotten", message, now);
    }
}

/// Part of Settings, so its button in the deck stays lit.
const PHONES: (Option<Sheet>, Sheet) = (Some(Sheet::Phones), Sheet::Settings);

/// The phone says that it hangs on a cable, but the video comes over Wi-Fi.
fn can_move(status: &Status) -> bool {
    status.phone.is_some() && status.cable.is_none() && status.info.plugged
}

/// What to call a phone that hasn't said its name yet.
fn called(name: &str) -> &str {
    if name.is_empty() {
        "Phone paired before"
    } else {
        name
    }
}

// Words for what went wrong

fn problem(about: About, details: &str) -> Message {
    use About::*;
    let (mark, title, text) = match about {
        Network => (
            Mark::Error,
            "The network stopped working",
            "Check the cable or Wi-Fi.",
        ),
        Video => (
            Mark::Error,
            "The video can't be shown",
            "Update the graphics driver, then restart PhoneCam.",
        ),
        About::Webcam => (
            Mark::Error,
            "The Windows webcam stopped",
            "Turn it off and on again.",
        ),
        About::Settings => (
            Mark::Caution,
            "Your settings weren't saved",
            "Check that the disk isn't full.",
        ),
        Code => (
            Mark::Caution,
            "The phones weren't removed",
            "They can still connect. Check that the disk isn't full.",
        ),
        Internet => (
            Mark::Caution,
            "The cable's internet setting didn't change",
            "Try again and choose Yes when Windows asks.",
        ),
    };
    let details = format!("PhoneCam, {about:?}: {details}");
    Message::new(mark, title, text).with("Copy details", Act::Copy(details))
}

/// "The camera refused 1920x1080@60 HEVC." in the user's words.
fn refused(error: &str) -> Option<Message> {
    let text = "PhoneCam uses its fastest mode instead.";
    let mode = error
        .strip_prefix("The camera refused ")
        .map(|m| m.trim_end_matches('.'));
    let title = match mode {
        None if error.is_empty() || error.starts_with("The camera stopped") => return None,
        None => return Some(Message::new(Mark::Caution, error, "")),
        Some(mode) => {
            let (size, sharper) = match mode.strip_suffix(" HEVC") {
                Some(size) => (size, " with HEVC"),
                None => (mode, ""),
            };
            match size {
                "auto" => format!("This phone can't send video{sharper}"),
                size => format!("This phone can't do {}{sharper}", readable(size)),
            }
        }
    };
    Some(Message::new(Mark::Caution, title, text))
}

/// "1920x1080@60" as "1080p at 60 fps".
fn readable(mode: &str) -> String {
    match mode.split_once('@') {
        Some((size, fps)) => {
            let height = size.split('x').next_back().unwrap_or(size);
            format!("{height}p at {fps} fps")
        }
        None => "Fastest for this phone".into(),
    }
}

fn tested(result: &Result<(f64, f64), String>) -> Message {
    match result {
        Ok((_, p95)) if *p95 <= 60.0 => Message::new(
            Mark::Ok,
            "Verified, under 60 ms",
            format!("95% of frames take {p95:.0} ms or less from real life to OBS."),
        ),
        Ok((_, p95)) => Message::new(
            Mark::Caution,
            format!("{:.0} ms over the 60 ms limit", p95 - 60.0),
            format!(
                "95% of frames take {p95:.0} ms or less from real life to OBS. Zooming to 2x or \
                 more can lower it."
            ),
        ),
        Err(why) if why.contains("OBS") => Message::new(
            Mark::Caution,
            "No result",
            "OBS got no picture. Show PhoneCam Live there and test again.",
        ),
        Err(_) => Message::new(
            Mark::Caution,
            "No result",
            "Keep the white frame fully in view and test again.",
        ),
    }
}

/// The filmed delay, if there is a test for this phone in this mode. Only that proves anything.
fn verified(status: &Status, s: &Settings) -> Option<f64> {
    let (ms, what) = s.tested.as_ref()?;
    (status.phone.is_some() && *what == status.info.tested_as()).then_some(*ms)
}

struct Reading {
    parts: Parts,
    sum: f64,
    /// Which part isn't in it.
    missing: Option<&'static str>,
}

impl Reading {
    fn new(speed: &Speed) -> Self {
        let parts = [speed.phone, speed.link, speed.pc, speed.obs];
        let known = parts.iter().flatten().sum();
        Self {
            parts,
            sum: speed.total.unwrap_or(known),
            missing: match (speed.phone, speed.obs) {
                (None, _) => Some("Without the phone's part"),
                (_, None) => Some("To this PC, without OBS"),
                _ => None,
            },
        }
    }
}

fn obs_mark(status: &Status) -> Mark {
    match status.speed.as_ref().is_some_and(|v| v.obs.is_some()) {
        true => Mark::On,
        false => Mark::Off,
    }
}

fn webcam_mark(status: &Status) -> Mark {
    match status.webcam {
        Webcam::Off => Mark::Off,
        Webcam::Starting => Mark::Busy,
        Webcam::On => Mark::On,
        Webcam::Failed(_) => Mark::Error,
    }
}

/// A window without a picture. True if its button was pressed.
fn blank(
    ui: &mut Ui,
    area: Rect,
    still: bool,
    lens: Lens,
    title: &str,
    text: &str,
    button: &str,
) -> bool {
    let l = look::look(ui);
    let high = if button.is_empty() { 310.0 } else { 350.0 };
    let size = vec2(460.0f32.min(area.width() - 40.0), high);
    let rect = Rect::from_center_size(area.center(), size);
    let mut ui = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Center)),
    );
    let now = if lens == Lens::Search {
        look::clock(&ui, still)
    } else {
        0.0
    };
    look::lens(&mut ui, lens, now);
    ui.add_space(20.0);
    look::text(&mut ui, title, look::semi(24.0), l.text, 29.0);
    ui.add_space(6.0);
    look::text(&mut ui, text, look::regular(15.0), l.text2, 23.0);
    ui.add_space(14.0);
    !button.is_empty() && look::button(&mut ui, Kind::Plain, button).clicked()
}

fn frame_sheet(ui: &mut Ui, status: &Status, s: &mut Settings) {
    look::heading(ui, "Frame");
    let shapes = std::iter::once((None, "As the camera sends it")).chain(
        ASPECTS
            .iter()
            .map(|(shape, use_for)| (Some(*shape), *use_for)),
    );
    let shapes: Vec<_> = shapes.collect();
    let view = &mut s.view;
    for (row, four) in shapes.chunks(4).enumerate() {
        ui.add_space(if row > 0 { 4.0 } else { 0.0 });
        let wide = ui.available_width();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (shape, used_for) in four {
                let (name, ratio) = match shape {
                    Some((w, h)) => (format!("{w}:{h}"), *w as f32 / *h as f32),
                    None => ("Full".into(), 1.6),
                };
                let r = look::shape(ui, wide, &name, ratio, *shape == view.aspect);
                look::tip(&r, used_for);
                if r.clicked() {
                    view.aspect = *shape;
                }
            }
        });
    }
    look::rule(ui);
    let left = (Some(icons::LEFT), Kind::Plain, "Turn left");
    let right = (Some(icons::RIGHT), Kind::Plain, "Turn right");
    let [left, right] = look::pair(ui, left, right);
    if left {
        turn(view, 3);
    }
    if right {
        turn(view, 1);
    }
    ui.add_space(12.0);
    if look::switch(ui, &mut view.mirror, "Mirror", "").changed() {
        view.crop.swap(0, 1);
    }
    ui.add_space(12.0);
    let zoom = status.info.camera(&s.camera).map(|c| c.zoom);
    if let Some((from, to)) = zoom.filter(|(from, to)| from < to) {
        look::scale(ui, "Zoom", &mut s.zoom, (from, to), 0.1, |v| {
            format!("{v:.1}x")
        });
        ui.add_space(12.0);
    }
    let upright = s.view.turns.is_multiple_of(2) && s.view.aspect.is_some_and(|(w, h)| w < h);
    look::fine(
        ui,
        if upright {
            "Sharper: hold the phone upright, then press Turn left or Turn right."
        } else {
            "Drag the edges of the picture to crop it. Zooming to 2x or more can lower the delay."
        },
    );
    ui.add_space(12.0);
    let changed = s.view != View::default() || s.zoom != 1.0;
    ui.add_enabled_ui(changed, |ui| {
        if look::button(ui, Kind::Plain, "Reset").clicked() {
            (s.view, s.zoom) = (View::default(), 1.0);
        }
    });
}

fn image(ui: &mut Ui, status: &Status, s: &mut Settings) {
    look::heading(ui, "Image");
    let Some(camera) = status.info.camera(&s.camera) else {
        return;
    };
    let (dark, bright) = camera.brightness;
    if dark < bright {
        let range = (dark as f32, bright as f32);
        let mut value = s.brightness as f32;
        look::scale(ui, "Brightness", &mut value, range, 1.0, |v| {
            format!("{v:.0}")
        });
        s.brightness = value as i32;
        ui.add_space(16.0);
    }
    look::switch(ui, &mut s.lock_focus, "Hold the focus", "");
    ui.add_space(12.0);
    let name = "Hold brightness and colour";
    look::switch(ui, &mut s.lock_exposure, name, "");
    if camera.torch {
        ui.add_space(12.0);
        look::switch(ui, &mut s.torch, "Phone's light", "");
    }
}

fn quality(ui: &mut Ui, status: &Status, s: &mut Settings) {
    look::heading(ui, "Quality");
    let Some(camera) = status.info.camera(&s.camera) else {
        return;
    };
    let before = s.clone();
    let cameras = &status.info.cameras;
    let current = cameras.iter().position(|c| c.id == camera.id).unwrap_or(0);
    let names: Vec<String> = cameras.iter().map(|c| c.name.clone()).collect();
    let chosen = match names.as_slice() {
        [_] => None,
        [a, b] if a.len().max(b.len()) < 16 => look::choice(ui, &[a, b], current),
        _ => look::list(ui, "Camera", &names, current),
    };
    if names.len() > 1 {
        ui.add_space(16.0);
    }
    if let Some(i) = chosen {
        s.camera = cameras[i].id.clone();
    }
    let modes: Vec<&str> = std::iter::once("auto")
        .chain(camera.modes.iter().map(String::as_str))
        .collect();
    let current = modes.iter().position(|m| *m == s.size).unwrap_or(0);
    let names: Vec<String> = modes.iter().map(|m| readable(m)).collect();
    if let Some(i) = look::list(ui, "Resolution", &names, current) {
        s.size = modes[i].into();
    }
    ui.add_space(16.0);
    let mut mbps = s.mbps as f32;
    let say = |v: f32| format!("{v:.0} Mbit/s");
    if look::scale(ui, "Data", &mut mbps, (2.0, 40.0), 1.0, say).changed() {
        s.mbps = mbps as u32;
    }
    if status.info.hevc {
        ui.add_space(16.0);
        let hint = "Same data, more detail. May be slower.";
        look::switch(ui, &mut s.hevc, "Sharper video (HEVC)", hint);
    }
    s.restarted(&before);
}

fn outputs(ui: &mut Ui, status: &Status, s: &mut Settings) {
    let l = look::look(ui);
    look::heading(ui, "Where the picture goes");
    let mark = obs_mark(status);
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_width(ui.available_width() - 40.0);
            look::text(ui, "OBS", look::regular(14.0), l.text, 19.0);
            look::fine(
                ui,
                match (mark, status.phone) {
                    (Mark::On, _) => "PhoneCam Live is in your scene.",
                    (_, Some(_)) => "Add the source PhoneCam Live to a visible scene.",
                    _ => "Waits for the phone.",
                },
            );
        });
        let (rect, _) = ui.allocate_exact_size(vec2(16.0, 38.0), Sense::hover());
        let colour = look::tone_of(l, mark).mark;
        let at = pos2(ui.max_rect().right() - 12.0, rect.center().y);
        look::mark(ui.painter(), at, 16.0, mark, colour, l.raised, 0.0);
    });
    look::rule(ui);
    let hint = "For Zoom, Teams and browsers. Choose PhoneCam as the camera there.";
    look::switch(ui, &mut s.webcam, "Webcam", hint);
}

// The pairing code

/// The code for the next phone to be paired.
fn new_code(engine: &Engine) -> Res<(phonecam_core::crypto::Key, qrcode::QrCode)> {
    let key = engine.phones.lock().unwrap().next;
    let code = qrcode::QrCode::new(pairing_text(&key)).map_err(|e| e.to_string())?;
    Ok((key, code))
}

/// The place for a picture and some words next to it.
fn card(ui: &mut Ui, area: Rect) -> (Ui, Rect) {
    let size = vec2(612.0, 390.0);
    let rect = Rect::from_center_size(area.center(), size).intersect(area);
    (ui.new_child(UiBuilder::new().max_rect(rect)), rect)
}

/// The lens, as big as the code.
fn lens_box(ui: &mut Ui, lens: Lens, now: f64) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(276.0), Sense::hover());
    let l = look::look(ui);
    ui.painter().rect_filled(rect, look::PANEL, l.surface);
    let inner = Rect::from_center_size(rect.center(), Vec2::splat(200.0));
    let mut ui = ui.new_child(UiBuilder::new().max_rect(inner));
    look::lens(&mut ui, lens, now);
}

fn draw_code(ui: &mut Ui, code: &qrcode::QrCode) {
    const QUIET: usize = 4; // the white edge that scanners need
    let across = code.width() + 2 * QUIET;
    // Whole pixels per square keep the edges sharp.
    let pixel = 1.0 / ui.ctx().pixels_per_point();
    let square = (276.0 / across as f32 / pixel).floor().max(2.0) * pixel;
    let (area, response) =
        ui.allocate_exact_size(Vec2::splat(square * across as f32), Sense::hover());
    response
        .widget_info(|| WidgetInfo::labeled(WidgetType::Image, true, "Pairing code for the phone"));
    ui.painter().rect_filled(area, 14, Color32::WHITE);
    for (i, colour) in code.to_colors().into_iter().enumerate() {
        if colour == qrcode::Color::Dark {
            let at = vec2(
                (i % code.width() + QUIET) as f32,
                (i / code.width() + QUIET) as f32,
            );
            let place = Rect::from_min_size(area.min + at * square, Vec2::splat(square));
            ui.painter().rect_filled(place, 0, Color32::BLACK);
        }
    }
}

#[test]
fn a_refused_mode_is_explained() {
    let title = |error| refused(error).map(|m| m.title);
    assert_eq!(
        title("The camera refused 1920x1080@60.").unwrap(),
        "This phone can't do 1080p at 60 fps"
    );
    assert_eq!(
        title("The camera refused 1280x720@30 HEVC.").unwrap(),
        "This phone can't do 720p at 30 fps with HEVC"
    );
    assert_eq!(title(""), None);
    assert_eq!(title("The camera stopped."), None);
}

/// Turning keeps the same part of the picture: the corner pixel's source stays inside it.
#[test]
fn a_cut_turns_with_the_picture() {
    let part = |view: View| {
        let ((w, h), rows) = view.map(1000, 600);
        let at = |x: f32, y: f32| rows.map(|r| (r[0] * x + r[1] * y + r[2]).round() as i32);
        let (a, b) = (at(0.0, 0.0), at(w as f32, h as f32));
        let sort = |i: usize| (a[i].min(b[i]), a[i].max(b[i]));
        (sort(0), sort(1))
    };
    for mirror in [false, true] {
        let mut view = View {
            crop: [10, 20, 30, 0],
            mirror,
            ..Default::default()
        };
        let kept = part(view);
        for right in [1, 1, 3, 1, 1, 1] {
            turn(&mut view, right);
            assert_eq!(part(view), kept);
        }
    }
}
