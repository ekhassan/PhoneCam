//! Short messages at the bottom right of the picture. They behave like Sonner
//! (sonner.emilkowal.ski): the newest is in front of a small stack that opens when pointed at.

use crate::icons;
use crate::look::{self, Button, Kind, Mark};
use egui::accesskit::{Live, Role};
use egui::emath::easing::cubic_out;
use egui::{
    Color32, CornerRadius, Rect, Sense, Stroke, Ui, UiBuilder, Vec2, WidgetInfo, WidgetType,
};
use egui::{pos2, vec2};

const GAP: f32 = 10.0;
const EDGE: f32 = 16.0;
/// How many can be seen while the stack is closed.
const SEEN: usize = 3;
const CORNER: u8 = 22;

/// What a message's button does.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    RetryWebcam,
    BlockInternet,
    UseCable,
    StopTest,
    Copy(String),
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Message {
    /// None is a small answer without a status.
    pub mark: Option<Mark>,
    pub title: String,
    pub text: String,
    pub button: Option<(&'static str, Act)>,
    /// Seconds done, of all.
    pub steps: Option<(u64, u64)>,
}

impl Message {
    pub fn new(mark: Mark, title: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            mark: Some(mark),
            title: title.into(),
            text: text.into(),
            ..Default::default()
        }
    }

    pub fn with(mut self, name: &'static str, act: Act) -> Self {
        self.button = Some((name, act));
        self
    }

    /// Working can't be closed: that would not stop the work.
    fn works(&self) -> bool {
        matches!(self.mark, Some(Mark::Busy | Mark::Film))
    }

    fn seconds(&self) -> f64 {
        match self.mark {
            // A note that offers something waits for the answer.
            Some(Mark::Note) if self.button.is_some() => f64::INFINITY,
            Some(Mark::Ok | Mark::Note) | None if self.text.is_empty() => 4.0,
            Some(Mark::Ok | Mark::Note) | None => 7.0,
            _ => f64::INFINITY,
        }
    }
}

/// A value on its way. A new target starts from where it is now.
#[derive(Clone, Copy)]
struct Slide {
    from: f32,
    to: f32,
    start: f64,
    time: f64,
}

impl Slide {
    fn new(from: f32, to: f32, start: f64, time: f64) -> Self {
        Self {
            from,
            to,
            start,
            time,
        }
    }

    fn at(&self, now: f64) -> f32 {
        if now >= self.start + self.time {
            return self.to; // also when `time` is 0
        }
        let part = ((now - self.start) / self.time).clamp(0.0, 1.0) as f32;
        self.from + (self.to - self.from) * cubic_out(part)
    }

    fn go(&mut self, to: f32, now: f64, time: f64) {
        if self.to != to {
            *self = Self::new(self.at(now), to, now, time);
        }
    }

    fn moving(&self, now: f64) -> bool {
        self.from != self.to && now < self.start + self.time
    }
}

struct Toast {
    id: &'static str,
    message: Message,
    left: f64,
    height: f32,
    /// How far it is above its place, and how much smaller.
    up: Slide,
    size: Slide,
    alpha: Slide,
    /// Sideways, for one that is swiped away.
    side: Slide,
    drag: Vec2,
    leaving: bool,
}

#[derive(Default)]
pub struct Toasts {
    /// The newest first.
    all: Vec<Toast>,
    open: bool,
    /// When it was drawn last; None after a pause.
    last: Option<f64>,
    /// Fades only, because Windows is set to less motion.
    pub still: bool,
}

impl Toasts {
    fn time(&self, seconds: f64) -> f64 {
        if self.still { 0.0 } else { seconds }
    }

    /// Shows a message, or changes the one with this id.
    pub fn put(&mut self, id: &'static str, message: Message, now: f64) {
        let left = message.seconds();
        let shown = self.all.iter_mut().find(|t| t.id == id && !t.leaving);
        if let Some(toast) = shown {
            if toast.message != message {
                (toast.message, toast.left) = (message, left);
            }
            return;
        }
        let move_in = self.time(0.4);
        let new = Toast {
            id,
            message,
            left,
            height: 0.0,
            up: Slide::new(-90.0, 0.0, now, move_in),
            size: Slide::new(1.0, 1.0, now, 0.0),
            alpha: Slide::new(0.0, 1.0, now, 0.4),
            side: Slide::new(0.0, 0.0, now, 0.0),
            drag: Vec2::ZERO,
            leaving: false,
        };
        self.all.insert(0, new);
    }

    pub fn drop(&mut self, id: &str, now: f64) {
        self.leave(id, now, None);
    }

    fn leave(&mut self, id: &str, now: f64, swiped: Option<Vec2>) {
        let time = self.time(0.24);
        let place = self.all.iter().filter(|t| !t.leaving);
        let behind = place.clone().position(|t| t.id == id) != Some(0);
        let Some(t) = self.all.iter_mut().find(|t| t.id == id && !t.leaving) else {
            return;
        };
        t.leaving = true;
        t.alpha.go(0.0, now, 0.2);
        let part = if behind && swiped.is_none() { 0.4 } else { 1.0 };
        match swiped {
            Some(way) if way.x > 0.0 => t.side = Slide::new(way.x, 420.0, now, time),
            _ => {
                let from = t.up.at(now) - swiped.map_or(0.0, |way| way.y);
                t.up = Slide::new(from, from - t.height * part, now, time);
            }
        }
        t.drag = Vec2::ZERO;
    }

    /// While nobody can see the window, no message runs out.
    pub fn pause(&mut self) {
        self.last = None;
    }

    /// Counts down, and moves everything to its place.
    fn step(&mut self, now: f64) {
        let passed = self.last.map_or(0.0, |last| now - last);
        self.last = Some(now);
        if !self.open {
            let mut over = vec![];
            for t in self.all.iter_mut().filter(|t| !t.leaving) {
                t.left -= passed;
                if t.left <= 0.0 {
                    over.push(t.id);
                }
            }
            for id in over {
                self.drop(id, now);
            }
        }
        self.all.retain(|t| !t.leaving || t.alpha.at(now) > 0.0);
        let (open, time) = (self.open, self.time(0.4));
        let mut above = 0.0;
        for (i, t) in self.all.iter_mut().filter(|t| !t.leaving).enumerate() {
            let back = i.min(SEEN) as f32;
            let (up, size) = if open {
                (above, 1.0)
            } else {
                (14.0 * back, 1.0 - 0.05 * back)
            };
            t.up.go(up, now, time);
            t.size.go(size, now, time);
            t.alpha
                .go(if open || i < SEEN { 1.0 } else { 0.0 }, now, 0.4);
            above += t.height + GAP;
        }
    }

    /// Draws them in the corner of `area`. Returns what the user pressed.
    pub fn show(&mut self, ui: &mut Ui, area: Rect) -> Option<Act> {
        let now = ui.input(|i| i.time);
        let width = 372.0f32.min(area.width() - 2.0 * EDGE);
        for t in &mut self.all {
            t.height = Self::height(ui, &t.message, width);
        }
        self.step(now);
        if self.all.is_empty() {
            self.open = false;
            return None;
        }
        let floor = area.bottom() - EDGE;
        let left = area.right() - EDGE - width;
        let time = self.time(0.2) as f32;
        let id = ui.id().with("toasts");
        let shown = ui.ctx().animate_bool_with_time(id, self.open, time);
        let front = self.all.iter().filter(|t| !t.leaving).map(|t| t.height);
        let front = front.clone().next().unwrap_or(0.0);
        let mut bounds = Rect::NOTHING;
        let (mut act, mut gone, mut focus) = (None, None, false);
        let count = self.all.iter().filter(|t| !t.leaving).count();
        let mut place = count;
        let open = self.open;
        for t in self.all.iter_mut().rev() {
            if !t.leaving {
                place -= 1;
            }
            let back = !t.leaving && place > 0;
            let alpha = t.alpha.at(now);
            if alpha <= 0.0 && !open {
                continue;
            }
            // Behind another one, only its upper edge shows.
            let height = if back {
                front + (t.height - front) * shown
            } else {
                t.height
            };
            let size = t.size.at(now);
            let top = floor - height - t.up.at(now) + t.drag.y;
            let middle = left + width / 2.0 + t.side.at(now) + t.drag.x;
            let rect = Rect::from_min_size(
                pos2(middle - width * size / 2.0, top),
                vec2(width * size, height * size),
            );
            let mut child = ui.new_child(UiBuilder::new().id_salt(t.id).max_rect(rect));
            child.set_clip_rect(area);
            child.set_opacity(alpha);
            if t.leaving {
                child.disable();
            } else {
                bounds |= rect;
            }
            let words = if back { shown } else { 1.0 };
            let done = paint(&mut child, rect, t, words, self.still);
            focus |= done.focus;
            act = act.or(done.act);
            if done.close {
                gone = Some((t.id, None));
            } else if let Some(way) = done.swiped {
                gone = Some((t.id, Some(way)));
            }
        }
        if let Some((id, way)) = gone {
            self.leave(id, now, way);
        }
        let pointer = ui.input(|i| i.pointer.latest_pos().filter(|_| i.pointer.has_pointer()));
        let was = self.open;
        self.open = focus || pointer.is_some_and(|at| bounds.expand(GAP / 2.0).contains(at));
        let slides = |t: &Toast| [t.up, t.size, t.alpha, t.side];
        let moving = |t: &Toast| slides(t).iter().any(|s| s.moving(now));
        if was != self.open || gone.is_some() || self.all.iter().any(moving) {
            ui.ctx().request_repaint();
        } else if !self.open {
            let next = self
                .all
                .iter()
                .map(|t| t.left)
                .fold(f64::INFINITY, f64::min);
            if next.is_finite() {
                ui.ctx().request_repaint_after_secs(next as f32);
            }
        }
        act
    }

    fn height(ui: &Ui, m: &Message, width: f32) -> f32 {
        let (title, text) = words(ui, m, width, Color32::WHITE);
        let mut high = 26.0 + title.size().y;
        if !m.text.is_empty() {
            high += 1.0 + text.size().y;
        }
        if m.steps.is_some() {
            high += 21.0;
        }
        if m.button.is_some() {
            high += 40.0;
        }
        high.ceil()
    }
}

type Words = std::sync::Arc<egui::Galley>;

fn words(ui: &Ui, m: &Message, width: f32, ink: Color32) -> (Words, Words) {
    let mark = if m.mark.is_some() { 30.0 } else { 0.0 };
    let cross = if m.works() { 4.0 } else { 38.0 };
    let wrap = width - 24.0 - mark - cross;
    (
        look::lay(ui, &m.title, look::semi(14.0), ink, wrap, 20.0),
        look::lay(ui, &m.text, look::regular(13.0), ink, wrap, 19.0),
    )
}

#[derive(Default)]
struct Done {
    act: Option<Act>,
    close: bool,
    swiped: Option<Vec2>,
    focus: bool,
}

fn paint(ui: &mut Ui, rect: Rect, t: &mut Toast, shown: f32, still: bool) -> Done {
    let l = look::look(ui);
    let tone = look::tone_of(l, t.message.mark.unwrap_or(Mark::Off));
    let mut done = Done::default();
    let sense = Sense::DRAG; // not a stop for the keyboard; its buttons are
    let body = ui.interact(rect, ui.id().with("body"), sense);
    let label = format!("{}. {}", t.message.title, t.message.text);
    body.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &label));
    ui.ctx().accesskit_node_builder(body.id, |node| {
        let bad = t.message.mark == Some(Mark::Error);
        node.set_role(if bad { Role::Alert } else { Role::Status });
        node.set_live(if bad { Live::Assertive } else { Live::Polite });
    });
    // Swiped to the right or down it goes away. The other ways resist.
    if !t.message.works() && !t.leaving {
        let resist = |d: f32| {
            if d > 0.0 {
                d
            } else {
                d / (1.5 + d.abs() / 20.0)
            }
        };
        let way = body.total_drag_delta().unwrap_or_default();
        let across = way.x.abs() > way.y.abs();
        if body.dragged() {
            t.drag = if across {
                vec2(resist(way.x), 0.0)
            } else {
                vec2(0.0, resist(way.y))
            };
        } else if body.drag_stopped() {
            let speed = ui.input(|i| i.pointer.velocity());
            let along = |v: Vec2| if across { v.x } else { v.y };
            let (far, fast) = (along(t.drag), along(speed));
            if far > 45.0 || far > 8.0 && fast > 110.0 {
                done.swiped = Some(t.drag);
            } else {
                t.up = Slide::new(t.up.to - t.drag.y, t.up.to, ui.input(|i| i.time), 0.2);
                t.drag = Vec2::ZERO;
            }
        }
    }
    look::float(
        ui.painter(),
        rect,
        CornerRadius::same(CORNER),
        tone.back,
        tone.line,
        l,
    );
    if shown <= 0.0 {
        return done;
    }
    ui.multiply_opacity(shown);
    ui.shrink_clip_rect(rect);
    let (title, text) = words(ui, &t.message, rect.width(), tone.text);
    let mut left = rect.left() + 14.0;
    let mut top = rect.top() + 13.0;
    if let Some(mark) = t.message.mark {
        let now = if t.message.works() {
            look::clock(ui, still)
        } else {
            0.0
        };
        let at = pos2(left + 10.0, top + 10.0);
        look::mark(ui.painter(), at, 20.0, mark, tone.mark, tone.back, now);
        left += 30.0;
    }
    let p = ui.painter();
    let high = title.size().y;
    p.galley(pos2(left, top), title, tone.text);
    top += high;
    if !t.message.text.is_empty() {
        let high = text.size().y;
        p.galley(pos2(left, top + 1.0), text, tone.text);
        top += 1.0 + high;
    }
    if let Some((passed, all)) = t.message.steps {
        let gap = (rect.right() - 28.0 - left) / (all - 1).max(1) as f32;
        for i in 0..all {
            let (high, colour) = if i < passed {
                (12.0, tone.mark)
            } else {
                (5.0, l.edge)
            };
            let at = pos2(left + 1.0 + i as f32 * gap, top + 15.0);
            let line = Rect::from_center_size(at, vec2(2.0, high));
            p.rect_filled(line, 1, colour);
        }
        top += 21.0;
    }
    if !t.message.works() {
        let at = pos2(rect.right() - 24.0, rect.top() + 23.0);
        let area = Rect::from_center_size(at, Vec2::splat(28.0));
        let r = ui.interact(area, ui.id().with("close"), Sense::click());
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Close"));
        if r.hovered() {
            ui.painter()
                .rect_filled(area, 13, tone.mark.gamma_multiply(0.2));
        }
        if r.has_focus() {
            let stroke = Stroke::new(2.0, tone.text);
            ui.painter()
                .rect_stroke(area, 13, stroke, egui::StrokeKind::Inside);
        }
        look::icon(ui.painter(), at, 15.0, icons::CLOSE, tone.text);
        done.focus |= r.has_focus();
        done.close = r.clicked();
    }
    if let Some((name, act)) = &t.message.button {
        let area = Rect::from_min_max(pos2(left, top + 10.0), rect.max);
        let mut child = ui.new_child(UiBuilder::new().max_rect(area));
        let r = child.add(Button {
            text: name,
            kind: Kind::Status(tone.mark),
            icon: None,
            width: 0.0,
        });
        done.focus |= r.has_focus();
        if r.clicked() {
            done.act = Some(act.clone());
        }
    }
    done
}

#[test]
fn messages_run_out_only_while_they_can_be_seen() {
    let mut toasts = Toasts::default();
    let alive = |t: &Toasts| {
        t.all
            .iter()
            .filter(|t| !t.leaving)
            .map(|t| t.id)
            .collect::<Vec<_>>()
    };
    toasts.put("bad", Message::new(Mark::Error, "Bad", ""), 0.0);
    toasts.put("good", Message::new(Mark::Ok, "Good", ""), 0.0);
    toasts.step(0.0);
    toasts.step(3.0);
    toasts.pause();
    toasts.step(100.0); // minimised for a while
    assert_eq!(alive(&toasts), ["good", "bad"]);
    toasts.open = true;
    toasts.step(110.0); // pointed at
    assert_eq!(alive(&toasts), ["good", "bad"]);
    toasts.open = false;
    toasts.step(111.5);
    assert_eq!(alive(&toasts), ["bad"]); // errors stay
    // Working turns into its result in the same place, and only then runs out.
    toasts.put("bad", Message::new(Mark::Busy, "Trying", ""), 112.0);
    toasts.step(200.0);
    toasts.put("bad", Message::new(Mark::Ok, "Done", ""), 200.0);
    assert_eq!(toasts.all.iter().filter(|t| !t.leaving).count(), 1);
    toasts.step(205.0);
    assert!(alive(&toasts).is_empty());
}
