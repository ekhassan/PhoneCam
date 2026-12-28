//! How the window looks: colours, fonts, marks and controls. design/design-system.html shows all
//! of them in every state.

use crate::icons::{self, Icon};
use egui::epaint::{RectShape, Shadow};
use egui::{
    Align2, Color32, CornerRadius, CursorIcon, EventFilter, FontFamily, FontId, Galley, Key, Label,
    Painter, Pos2, Rect, Response, RichText, Sense, Shape, Stroke, StrokeKind, Theme, Tooltip, Ui,
    Vec2, WidgetInfo, WidgetType, pos2, vec2,
};
use std::f32::consts::TAU;
use std::sync::Arc;

const fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

const fn clear(v: u32, percent: u32) -> Color32 {
    let alpha = (percent * 255 / 100) as u8;
    Color32::from_rgba_unmultiplied_const((v >> 16) as u8, (v >> 8) as u8, v as u8, alpha)
}

/// The colours of one status.
#[derive(Clone, Copy)]
pub struct Tone {
    pub mark: Color32,
    pub text: Color32,
    pub back: Color32,
    pub line: Color32,
}

const fn tone(mark: u32, text: u32, back: u32, line: u32) -> Tone {
    Tone {
        mark: rgb(mark),
        text: rgb(text),
        back: rgb(back),
        line: rgb(line),
    }
}

/// Shades of one blue, and four status colours that never mean anything else.
pub struct Look {
    pub surface: Color32,
    pub raised: Color32,
    pub field: Color32,
    well: Color32,
    pub line: Color32,
    pub edge: Color32,
    pub text: Color32,
    pub text2: Color32,
    pub off: Color32,
    pub accent: Color32,
    accent_hover: Color32,
    accent_press: Color32,
    on_accent: Color32,
    pick: Color32,
    pub on_pick: Color32,
    loud: Color32,
    on_loud: Color32,
    focus: Color32,
    /// The delay's parts: phone (and OBS), network, PC.
    pub parts: [Color32; 3],
    pub fill: Color32,
    hover: Color32,
    press: Color32,
    pub success: Tone,
    pub warning: Tone,
    pub error: Tone,
    info: Tone,
    pub on_status: Color32,
    pub shadow: Color32,
}

const DARK: Look = Look {
    surface: rgb(0x131D2E),
    raised: rgb(0x202E46),
    field: rgb(0x080F1C),
    well: rgb(0x080F1C),
    line: rgb(0x3A4559),
    edge: rgb(0x6A7B99),
    text: rgb(0xEFF4FC),
    text2: rgb(0xAFBBD1),
    off: rgb(0x4F5E79),
    accent: rgb(0xA3BBE7),
    accent_hover: rgb(0xC5D5F2),
    accent_press: rgb(0x7D9CD4),
    on_accent: rgb(0x080F1C),
    pick: rgb(0x2F446D),
    on_pick: rgb(0xF8FAFE),
    loud: rgb(0xDFE8F9),
    on_loud: rgb(0x080F1C),
    focus: rgb(0xC5D5F2),
    parts: [rgb(0xDFE8F9), rgb(0xA3BBE7), rgb(0x5779B9)],
    fill: clear(0xA3BBE7, 17),
    hover: clear(0xA3BBE7, 11),
    press: clear(0xA3BBE7, 28),
    success: tone(0x69D98D, 0xDBF2E0, 0x112D1A, 0x2B663E),
    warning: tone(0xFBBA52, 0xF9E9D2, 0x342306, 0x74500F),
    error: tone(0xF97770, 0xFFE3DF, 0x3B1C1A, 0x83423E),
    info: tone(0x7CB5F5, 0xDBEDFF, 0x13283E, 0x2F5A89),
    on_status: rgb(0x0B0F18),
    shadow: clear(0x01030A, 60),
};

const LIGHT: Look = Look {
    surface: rgb(0xF8FAFE),
    raised: rgb(0xF8FAFE),
    field: rgb(0xC5D5F2),
    well: rgb(0xDFE8F9),
    line: rgb(0xCDD5E3),
    edge: rgb(0x6A7B99),
    text: rgb(0x080F1C),
    text2: rgb(0x3A4559),
    off: rgb(0x8D9CB7),
    accent: rgb(0x3F5D94),
    accent_hover: rgb(0x2F446D),
    accent_press: rgb(0x202E46),
    on_accent: rgb(0xF8FAFE),
    pick: rgb(0xC5D5F2),
    on_pick: rgb(0x131D2E),
    loud: rgb(0x131D2E),
    on_loud: rgb(0xF8FAFE),
    focus: rgb(0x3F5D94),
    parts: [rgb(0x131D2E), rgb(0x3F5D94), rgb(0x5779B9)],
    fill: clear(0x3F5D94, 12),
    hover: clear(0x3F5D94, 8),
    press: clear(0x3F5D94, 21),
    success: tone(0x1A763F, 0x0D3A1E, 0xE6F9EA, 0xA1D7AE),
    warning: tone(0x965D14, 0x482800, 0xFFF1DF, 0xE6C18C),
    error: tone(0xBE222A, 0x4E201E, 0xFFEDEA, 0xF7B4AD),
    info: tone(0x1364B0, 0x123152, 0xE6F5FF, 0xA2CBFB),
    on_status: rgb(0xFFFFFF),
    shadow: clear(0x1C2A47, 22),
};

/// Corners: small, control, panel.
const SMALL: u8 = 10;
const CONTROL: u8 = 16;
pub const PANEL: u8 = 26;
/// The dark layer over the part of the picture that is cut off, and behind a question.
pub const SHADE: Color32 = clear(0x04070E, 70);

pub fn look(ui: &Ui) -> &'static Look {
    of(ui.visuals().dark_mode)
}

pub fn of(dark: bool) -> &'static Look {
    if dark { &DARK } else { &LIGHT }
}

pub fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn semi(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semi".into()))
}

/// For numbers: every digit is equally wide.
pub fn wide(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("wide".into()))
}

/// Teaches egui's own parts (lists, text fields, scroll bars) the same look.
pub fn apply(ctx: &egui::Context, still: bool) {
    let mut fonts = egui::FontDefinitions::default();
    let ours: [(&str, &'static [u8]); 3] = [
        ("regular", include_bytes!("../fonts/regular.ttf")),
        ("semi", include_bytes!("../fonts/semi.ttf")),
        ("wide", include_bytes!("../fonts/wide.ttf")),
    ];
    for (name, bytes) in ours {
        let data = egui::FontData::from_static(bytes);
        fonts.font_data.insert(name.into(), Arc::new(data));
    }
    // Phone names can be in any script; Windows' own font knows many.
    let mut others = fonts.families[&FontFamily::Proportional].clone();
    if let Ok(font) = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
        let data = egui::FontData::from_owned(font);
        fonts.font_data.insert("segoe".into(), Arc::new(data));
        others.insert(0, "segoe".into());
    }
    for (family, name) in [
        (FontFamily::Proportional, "regular"),
        (FontFamily::Name("semi".into()), "semi"),
        (FontFamily::Name("wide".into()), "wide"),
    ] {
        let all = [vec![name.to_string()], others.clone()].concat();
        fonts.families.insert(family, all);
    }
    ctx.set_fonts(fonts);
    // The ready-made circles in the font picture bleed a line above small dots.
    ctx.tessellation_options_mut(|o| o.prerasterized_discs = false);
    for (theme, l) in [(Theme::Dark, &DARK), (Theme::Light, &LIGHT)] {
        ctx.style_mut_of(theme, |style| {
            for font in style.text_styles.values_mut() {
                *font = regular(14.0);
            }
            if still {
                style.animation_time = 0.0;
            }
            let space = &mut style.spacing;
            space.item_spacing = vec2(8.0, 0.0);
            space.button_padding = vec2(12.0, 5.0);
            space.interact_size.y = 38.0;
            space.menu_margin = 4.into();
            space.icon_width = 16.0;
            style.interaction.selectable_labels = false;
            let v = &mut style.visuals;
            v.panel_fill = l.surface;
            v.window_fill = l.raised;
            v.window_stroke = Stroke::new(1.0, l.line);
            v.menu_corner_radius = CONTROL.into();
            v.popup_shadow = Shadow {
                offset: [0, 10],
                blur: 30,
                spread: 0,
                color: l.shadow,
            };
            v.text_edit_bg_color = Some(l.well);
            v.weak_text_color = Some(l.text2);
            v.selection.bg_fill = l.pick;
            v.selection.stroke = Stroke::new(2.0, l.focus);
            v.text_cursor.stroke = Stroke::new(1.5, l.text);
            v.interact_cursor = Some(CursorIcon::PointingHand);
            let w = &mut v.widgets;
            for (state, line) in [
                (&mut w.noninteractive, Stroke::new(1.0, l.line)),
                (&mut w.inactive, Stroke::new(1.0, l.edge)),
                (&mut w.hovered, Stroke::new(1.5, l.accent)),
                (&mut w.active, Stroke::new(2.0, l.focus)),
                (&mut w.open, Stroke::new(1.5, l.accent)),
            ] {
                state.bg_fill = l.edge;
                state.weak_bg_fill = l.well;
                state.bg_stroke = line;
                state.fg_stroke = Stroke::new(1.5, l.text);
                state.corner_radius = CONTROL.into();
                state.expansion = 0.0;
            }
        });
    }
}

// Text

pub fn lay(
    ui: &Ui,
    text: &str,
    font: FontId,
    colour: Color32,
    wrap: f32,
    line: f32,
) -> Arc<Galley> {
    let mut job = egui::text::LayoutJob::simple(text.into(), font, colour, wrap);
    job.sections[0].format.line_height = Some(line);
    ui.painter().layout_job(job)
}

pub fn text(ui: &mut Ui, text: &str, font: FontId, colour: Color32, line: f32) -> Response {
    let text = RichText::new(text).font(font).color(colour);
    ui.add(Label::new(text.line_height(Some(line))).wrap())
}

/// The heading of a panel.
pub fn heading(ui: &mut Ui, name: &str) {
    text(ui, name, semi(19.0), look(ui).text, 23.0);
    ui.add_space(16.0);
}

/// A second, quieter text.
pub fn fine(ui: &mut Ui, words: &str) {
    text(ui, words, regular(13.0), look(ui).text2, 19.0);
}

pub fn rule(ui: &mut Ui) {
    ui.add_space(16.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0, look(ui).line);
    ui.add_space(16.0);
}

/// Extra words for something pointed at. Never something the user has to know.
pub fn tip(response: &Response, words: &str) {
    let mut tip = Tooltip::for_enabled(response);
    let l = of(response.ctx.global_style().visuals.dark_mode);
    let frame = egui::Frame::new()
        .fill(l.loud)
        .corner_radius(CONTROL)
        .inner_margin(egui::Margin::symmetric(11, 7));
    tip.popup = tip.popup.frame(frame);
    tip.show(|ui| {
        ui.set_max_width(270.0);
        text(ui, words, regular(13.0), l.on_loud, 18.0);
    });
}

// Marks: the shape says what the status is, not only the colour

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mark {
    Off,
    Busy,
    /// Working, row by row: the delay test.
    Film,
    On,
    Ok,
    Caution,
    Error,
    /// Good to know; nothing to fix.
    Note,
}

/// Seconds for the loaders. They move only while something is being waited for, and slowly
/// enough to cost next to nothing.
pub fn clock(ui: &Ui, still: bool) -> f64 {
    if still {
        return 0.35;
    }
    ui.ctx().request_repaint_after_secs(0.05);
    ui.input(|i| i.time)
}

/// A grid of dots with a light that runs through it; `at` says when a dot's turn is, from 0 to 1.
/// A dot without a turn (-1) is always lit, and None leaves its place empty.
fn dots(
    p: &Painter,
    c: Pos2,
    (n, gap, r): (i32, f32, f32),
    turn: f32,
    colour: Color32,
    at: impl Fn(f32, f32) -> Option<f32>,
) {
    let half = (n - 1) as f32 / 2.0;
    for i in 0..n * n {
        let (x, y) = ((i % n) as f32 - half, (i / n) as f32 - half);
        let Some(at) = at(x, y) else { continue };
        let since = (turn - at).rem_euclid(1.0);
        let light = if at < 0.0 {
            1.0
        } else {
            1.0 - 0.82 * ((since - 0.08) / 0.57).clamp(0.0, 1.0)
        };
        p.circle_filled(c + vec2(x, y) * gap, r, colour.gamma_multiply(light));
    }
}

fn around(x: f32, y: f32) -> f32 {
    (x.atan2(-y) / TAU).rem_euclid(1.0)
}

/// `cut` is the colour behind the mark; `now` comes from `clock`.
pub fn mark(p: &Painter, c: Pos2, size: f32, mark: Mark, colour: Color32, cut: Color32, now: f64) {
    let k = size / 16.0;
    let at = |x: f32, y: f32| c + vec2(x - 8.0, y - 8.0) * k;
    let line = |points: &[(f32, f32)]| {
        let points = points.iter().map(|&(x, y)| at(x, y)).collect();
        p.line(points, Stroke::new(1.8 * k, cut));
    };
    let turn = (now / 1.1).fract() as f32;
    match mark {
        Mark::Off => {
            p.circle_stroke(c, 5.6 * k, Stroke::new(1.8 * k, colour));
        }
        Mark::Film => dots(p, c, (3, 5.0 * k, 1.9 * k), turn, colour, |_, y| {
            Some((y + 1.0) / 3.0)
        }),
        Mark::Busy => {
            p.circle_filled(c, 1.9 * k, colour.gamma_multiply(0.18));
            dots(p, c, (3, 5.0 * k, 1.9 * k), turn, colour, |x, y| {
                (x != 0.0 || y != 0.0).then(|| around(x, y))
            });
        }
        Mark::On => {
            p.circle_filled(c, 6.4 * k, colour);
        }
        Mark::Ok => {
            p.circle_filled(c, 7.0 * k, colour);
            line(&[(4.9, 8.3), (7.1, 10.5), (11.1, 5.9)]);
        }
        Mark::Caution => {
            let corners = [at(8.0, 1.8), at(15.0, 14.0), at(1.0, 14.0)].to_vec();
            let round = Stroke::new(1.4 * k, colour);
            p.add(Shape::convex_polygon(corners, colour, round));
            line(&[(8.0, 6.0), (8.0, 9.8)]);
            p.circle_filled(at(8.0, 12.0), 1.1 * k, cut);
        }
        Mark::Error => {
            let corners = [
                (5.1, 1.0),
                (10.9, 1.0),
                (15.0, 5.1),
                (15.0, 10.9),
                (10.9, 15.0),
                (5.1, 15.0),
                (1.0, 10.9),
                (1.0, 5.1),
            ];
            let corners = corners.iter().map(|&(x, y)| at(x, y)).collect();
            p.add(Shape::convex_polygon(corners, colour, Stroke::NONE));
            line(&[(5.4, 5.4), (10.6, 10.6)]);
            line(&[(10.6, 5.4), (5.4, 10.6)]);
        }
        Mark::Note => {
            p.circle_filled(c, 7.0 * k, colour);
            line(&[(8.0, 7.5), (8.0, 11.2)]);
            p.circle_filled(at(8.0, 4.7), 1.1 * k, cut);
        }
    }
}

/// A mark in its own status colour.
pub fn tone_of(l: &Look, mark: Mark) -> Tone {
    match mark {
        Mark::Ok | Mark::On => l.success,
        Mark::Caution => l.warning,
        Mark::Error => l.error,
        Mark::Note => l.info,
        Mark::Off | Mark::Busy | Mark::Film => Tone {
            mark: l.accent,
            text: l.text,
            back: l.raised,
            line: l.line,
        },
    }
}

/// The big drawing of a lens, for a window without a picture.
#[derive(Clone, Copy, PartialEq)]
pub enum Lens {
    /// A radar sweep: looking for the phone.
    Search,
    Ready,
    On,
    Caution,
    Error,
}

pub fn lens(ui: &mut Ui, kind: Lens, now: f64) {
    let l = look(ui);
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(200.0), Sense::hover());
    let (p, c) = (ui.painter(), rect.center());
    let colour = match kind {
        Lens::Caution => l.warning.mark,
        Lens::Error => l.error.mark,
        _ => l.text,
    };
    if kind == Lens::Search {
        let turn = (now / 2.0).fract() as f32;
        dots(p, c, (7, 27.0, 9.0), turn, l.accent, |x, y| {
            let far = x.hypot(y);
            (far <= 3.3).then(|| if far == 0.0 { -1.0 } else { around(x, y) })
        });
        return;
    }
    let hot = kind == Lens::On;
    for i in 0..60 {
        let way = Vec2::angled(TAU * i as f32 / 60.0 - TAU / 4.0);
        let end = if i % 5 == 0 { 98.0 } else { 95.0 };
        let colour = if hot { colour } else { l.line };
        p.line_segment([c + way * 87.0, c + way * end], Stroke::new(2.2, colour));
    }
    let bright = matches!(kind, Lens::Ready | Lens::On);
    let ring = if bright { colour } else { l.line };
    let width = if bright { 3.0 } else { 1.6 };
    p.circle_stroke(c, 76.0, Stroke::new(width, ring));
    match kind {
        Lens::Ready => {
            p.circle_stroke(c, 48.0, Stroke::new(5.0, colour));
            p.circle_filled(c, 22.0, colour);
        }
        Lens::On => {
            p.circle_filled(c, 58.0, colour);
            let arc = (0..=16).map(|i| c + 36.0 * Vec2::angled(TAU * (0.5 + i as f32 / 64.0)));
            let shine = l.field.gamma_multiply(0.75);
            p.line(arc.collect(), Stroke::new(6.0, shine));
        }
        Lens::Caution => mark(p, c, 121.6, Mark::Caution, colour, l.field, now),
        Lens::Error => mark(p, c, 121.6, Mark::Error, colour, l.field, now),
        Lens::Search => {}
    }
}

pub fn icon(p: &Painter, c: Pos2, size: f32, icon: Icon, colour: Color32) {
    let k = size / 24.0;
    let width = 1.6 * (size / 20.0).max(0.9);
    for line in icon {
        let points: Vec<Pos2> = line
            .iter()
            .map(|[x, y]| c + vec2(x - 12.0, y - 12.0) * k)
            .collect();
        if points.len() == 2 && points[0].distance(points[1]) < 0.1 {
            p.circle_filled(points[0], width * 0.6, colour);
        } else if points.first() == points.last() {
            let open = points[1..].to_vec();
            p.add(Shape::closed_line(open, Stroke::new(width, colour)));
        } else {
            p.line(points, Stroke::new(width, colour));
        }
    }
}

// Controls

fn ring(ui: &Ui, r: &Response, rect: Rect, corner: u8) {
    if r.has_focus() {
        let stroke = Stroke::new(2.0, look(ui).focus);
        let rect = rect.expand(2.0);
        ui.painter()
            .rect_stroke(rect, corner + 2, stroke, StrokeKind::Outside);
    }
}

/// Shrinks to 97% while pressed.
fn pressed(ui: &Ui, r: &Response, rect: Rect) -> Rect {
    let down = r.is_pointer_button_down_on();
    let time = ui.style().animation_time * 0.8;
    let t = ui.ctx().animate_bool_with_time(r.id, down, time);
    rect.shrink2(rect.size() * 0.015 * t)
}

/// Clear, pointed at, or pressed.
fn touch(l: &Look, r: &Response) -> Color32 {
    if r.is_pointer_button_down_on() {
        l.press
    } else if r.hovered() {
        l.hover
    } else {
        Color32::TRANSPARENT
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Main,
    Plain,
    Bare,
    /// For what can't be undone.
    Risk,
    /// In a message, with that status' colour.
    Status(Color32),
}

pub struct Button<'a> {
    pub text: &'a str,
    pub kind: Kind,
    pub icon: Option<Icon>,
    /// 0 for as wide as the text.
    pub width: f32,
}

pub fn button(ui: &mut Ui, kind: Kind, text: &str) -> Response {
    let icon = None;
    let width = 0.0;
    ui.add(Button {
        text,
        kind,
        icon,
        width,
    })
}

impl egui::Widget for Button<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let l = look(ui);
        let on = ui.is_enabled();
        let small = matches!(self.kind, Kind::Status(_));
        let (height, size, pad, corner) = if small {
            (30.0, 13.0, 12.0, 13)
        } else {
            (36.0, 14.0, 16.0, CONTROL)
        };
        let galley = lay(
            ui,
            self.text,
            semi(size),
            Color32::PLACEHOLDER,
            f32::INFINITY,
            20.0,
        );
        let extra = if self.icon.is_some() { 26.0 } else { 0.0 };
        let inside = galley.size().x + extra;
        let width = self.width.max(inside + 2.0 * pad);
        let (rect, r) = ui.allocate_exact_size(vec2(width, height), Sense::click());
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, on, self.text));
        let (down, over) = (r.is_pointer_button_down_on(), r.hovered());
        let pick = |normal, hover, press| match (down, over) {
            (true, _) => press,
            (_, true) => hover,
            _ => normal,
        };
        let nothing = Color32::TRANSPARENT;
        let (back, front) = match self.kind {
            Kind::Bare if !on => (nothing, l.off),
            _ if !on => (l.hover, l.off),
            Kind::Main => (pick(l.accent, l.accent_hover, l.accent_press), l.on_accent),
            Kind::Plain => (pick(l.fill, l.press, l.press), l.text),
            Kind::Bare => (pick(nothing, l.hover, l.press), l.accent),
            Kind::Risk if down => (l.error.mark, l.on_status),
            Kind::Risk => (pick(nothing, l.hover, nothing), l.error.text),
            Kind::Status(c) if c == l.accent => (pick(l.fill, l.press, l.press), l.text),
            Kind::Status(c) => {
                let near = c.lerp_to_gamma(l.text, 0.14);
                (pick(c, near, near), l.on_status)
            }
        };
        ring(ui, &r, rect, corner);
        let rect = pressed(ui, &r, rect);
        // The colours above already show that it's off; egui would fade them once more.
        let mut p = ui.painter().clone();
        p.set_opacity(1.0);
        p.rect_filled(rect, corner, back);
        if self.kind == Kind::Risk && on {
            let stroke = Stroke::new(2.0, l.error.mark);
            p.rect_stroke(rect, corner, stroke, StrokeKind::Inside);
        }
        let left = rect.center().x - inside / 2.0;
        if let Some(i) = self.icon {
            icon(&p, pos2(left + 9.0, rect.center().y), 18.0, i, front);
        }
        let at = pos2(left + extra, rect.center().y - galley.size().y / 2.0);
        p.galley(at, galley, front);
        r
    }
}

/// A small button that is only an icon.
pub fn small(ui: &mut Ui, rect: Rect, icon_: Icon, name: &str) -> bool {
    let l = look(ui);
    let r = ui.interact(rect, ui.id().with(name), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, name));
    ring(ui, &r, rect, SMALL);
    let rect = pressed(ui, &r, rect);
    ui.painter().rect_filled(rect, SMALL, touch(l, &r));
    let ink = if r.hovered() { l.text } else { l.text2 };
    icon(ui.painter(), rect.center(), 16.0, icon_, ink);
    r.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// One line of a list: what it is and how it's doing. `room` is kept free at its right end.
pub fn row(ui: &mut Ui, icon_: Icon, name: &str, words: &str, on: bool, room: f32) -> Rect {
    let l = look(ui);
    let width = ui.available_width() - 34.0 - room - if on { 24.0 } else { 0.0 };
    let font = if on { semi(14.0) } else { regular(14.0) };
    let title = lay(ui, name, font, l.text, width, 19.0);
    let more = lay(ui, words, regular(13.0), l.text2, width, 18.0);
    let high = title.size().y + more.size().y;
    let size = vec2(ui.available_width(), high + 22.0);
    let (rect, r) = ui.allocate_exact_size(size, Sense::hover());
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, format!("{name}. {words}")));
    let p = ui.painter();
    let mid = rect.center().y;
    let ink = if on { l.accent } else { l.text2 };
    icon(p, pos2(rect.left() + 11.0, mid), 22.0, icon_, ink);
    let top = pos2(rect.left() + 34.0, mid - high / 2.0);
    let below = top + vec2(0.0, title.size().y);
    p.galley(top, title, l.text);
    p.galley(below, more, l.text2);
    if on {
        let at = pos2(rect.right() - room - 8.0, mid);
        mark(p, at, 16.0, Mark::On, l.success.mark, l.raised, 0.0);
    }
    rect
}

/// Two buttons that share a row.
pub fn pair(
    ui: &mut Ui,
    a: (Option<Icon>, Kind, &str),
    b: (Option<Icon>, Kind, &str),
) -> [bool; 2] {
    let width = (ui.available_width() - 8.0) / 2.0;
    ui.horizontal(|ui| {
        [a, b].map(|(icon, kind, text)| {
            ui.add(Button {
                text,
                kind,
                icon,
                width,
            })
            .clicked()
        })
    })
    .inner
}

/// An on/off switch with its words in front. It works at once.
pub fn switch(ui: &mut Ui, on: &mut bool, name: &str, hint: &str) -> Response {
    let l = look(ui);
    let works = ui.is_enabled();
    let width = ui.available_width();
    let ink = if works { l.text } else { l.off };
    let title = lay(ui, name, regular(14.0), ink, width - 58.0, 19.0);
    let more = (!hint.is_empty()).then(|| {
        let ink = if works { l.text2 } else { l.off };
        lay(ui, hint, regular(13.0), ink, width - 58.0, 18.0)
    });
    let words = title.size().y + more.as_ref().map_or(0.0, |m| m.size().y);
    let (rect, mut r) = ui.allocate_exact_size(vec2(width, words.max(32.0)), Sense::click());
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, works, *on, name));
    let top = rect.center().y - words / 2.0;
    let below = top + title.size().y;
    let p = ui.painter();
    p.galley(pos2(rect.left(), top), title, ink);
    if let Some(more) = more {
        p.galley(pos2(rect.left(), below), more, ink);
    }
    let body = Rect::from_center_size(pos2(rect.right() - 21.0, rect.center().y), vec2(42.0, 24.0));
    if r.hovered() {
        p.rect_filled(body.expand(4.0), 16, touch(l, &r));
    }
    let time = ui.style().animation_time * 0.8;
    let t = ui.ctx().animate_bool_with_time(r.id, *on, time);
    let fade = if works { 1.0 } else { 0.45 };
    let back = l.well.lerp_to_gamma(l.accent, t).gamma_multiply(fade);
    let edge = l.edge.lerp_to_gamma(l.accent, t).gamma_multiply(fade);
    p.rect(body, 12, back, Stroke::new(1.5, edge), StrokeKind::Inside);
    let knob = pos2(body.left() + 12.0 + 18.0 * t, body.center().y);
    if t > 0.5 {
        p.circle_filled(knob, 8.0, l.on_accent.gamma_multiply(fade));
    } else {
        p.circle_stroke(knob, 6.5, Stroke::new(3.0, edge));
    }
    ring(ui, &r, body, 12);
    r.on_hover_cursor(CursorIcon::PointingHand)
}

/// A slider engraved like the ring of a lens.
pub fn scale(
    ui: &mut Ui,
    name: &str,
    value: &mut f32,
    (from, to): (f32, f32),
    step: f32,
    say: impl Fn(f32) -> String,
) -> Response {
    let l = look(ui);
    let on = ui.is_enabled();
    let ink = if on { l.text } else { l.off };
    let size = vec2(ui.available_width(), 52.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let track = rect.with_min_y(rect.top() + 23.0);
    let id = ui.id().with(name);
    let mut r = ui.interact(track, id, Sense::click_and_drag());
    let old = *value;
    if let Some(at) = r.interact_pointer_pos() {
        let part = (at.x - track.left() - 3.0) / (track.width() - 6.0);
        *value = from + (to - from) * part.clamp(0.0, 1.0);
    }
    if r.has_focus() {
        let keys = EventFilter {
            horizontal_arrows: true,
            ..Default::default()
        };
        ui.memory_mut(|m| m.set_focus_lock_filter(id, keys));
    }
    let focus = r.has_focus(); // not inside `input`, which holds egui's lock
    let steps = ui.input(|i| {
        use egui::accesskit::Action::*;
        let keys = |key| if focus { i.num_presses(key) } else { 0 };
        let asked = |action| i.num_accesskit_action_requests(id, action);
        (keys(Key::ArrowRight) + asked(Increment)) as f32
            - (keys(Key::ArrowLeft) + asked(Decrement)) as f32
    });
    *value = (((*value + steps * step) / step).round() * step).clamp(from, to);
    if *value != old {
        r.mark_changed();
    }
    let shown = *value;
    r.widget_info(|| WidgetInfo::slider(on, shown as f64, name));
    ui.ctx().accesskit_node_builder(id, |node| {
        use egui::accesskit::Action::*;
        node.set_min_numeric_value(from as f64);
        node.set_max_numeric_value(to as f64);
        node.set_numeric_value_step(step as f64);
        node.set_value(say(shown));
        node.add_action(Increment);
        node.add_action(Decrement);
    });
    let p = ui.painter();
    let top = rect.top() + 10.0;
    let left = pos2(rect.left(), top);
    p.text(left, Align2::LEFT_CENTER, name, regular(14.0), ink);
    let right = pos2(rect.right(), top);
    p.text(right, Align2::RIGHT_CENTER, say(shown), semi(14.0), ink);
    let place = |v: f32| track.left() + 3.0 + (v - from) / (to - from) * (track.width() - 6.0);
    let zero = place(0.0f32.clamp(from, to));
    let thumb = place(shown);
    let hot = zero.min(thumb)..=zero.max(thumb);
    let fade = if on { 1.0 } else { 0.4 };
    let mut x = track.left() + 1.0;
    while x + 2.0 <= track.right() {
        let (high, colour) = if hot.contains(&(x + 1.0)) {
            (18.0, l.accent)
        } else {
            (8.0, l.edge)
        };
        let line = Rect::from_center_size(pos2(x + 1.0, track.center().y), vec2(2.0, high));
        p.rect_filled(line, 0, colour.gamma_multiply(fade));
        x += 7.0;
    }
    let body = Rect::from_center_size(pos2(thumb, track.center().y), vec2(6.0, 26.0));
    let drag = r.is_pointer_button_down_on();
    if drag || r.hovered() {
        p.rect_filled(body.expand(5.0), 8, if drag { l.accent } else { l.edge });
    }
    p.rect_filled(body.expand(3.0), 6, l.raised);
    let colour = if drag { l.accent } else { l.text };
    p.rect_filled(body, 3, colour.gamma_multiply(fade));
    ring(ui, &r, track, SMALL);
    r.on_hover_and_drag_cursor(CursorIcon::ResizeHorizontal)
}

/// For two to four short choices. Returns a new one.
pub fn choice(ui: &mut Ui, names: &[&str], current: usize) -> Option<usize> {
    let l = look(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
    ui.painter().rect_filled(rect, CONTROL, l.well);
    let inner = rect.shrink(3.0);
    let width = (inner.width() - 2.0 * (names.len() - 1) as f32) / names.len() as f32;
    let mut chosen = None;
    for (i, name) in names.iter().enumerate() {
        let left = inner.left() + i as f32 * (width + 2.0);
        let part = Rect::from_min_size(pos2(left, inner.top()), vec2(width, inner.height()));
        let r = ui.interact(part, ui.id().with(("choice", name)), Sense::click());
        let on = i == current;
        r.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, on, name));
        let part = pressed(ui, &r, part);
        let (back, ink, font) = if on {
            (l.pick, l.on_pick, semi(14.0))
        } else if r.hovered() {
            (l.hover, l.text, regular(14.0))
        } else {
            (Color32::TRANSPARENT, l.text2, regular(14.0))
        };
        ui.painter().rect_filled(part, CONTROL - 3, back);
        ui.painter()
            .text(part.center(), Align2::CENTER_CENTER, name, font, ink);
        ring(ui, &r, part.shrink(2.0), CONTROL - 5);
        if r.on_hover_cursor(CursorIcon::PointingHand).clicked() && !on {
            chosen = Some(i);
        }
    }
    chosen
}

/// A list that opens. Returns a new choice.
pub fn list(ui: &mut Ui, name: &str, items: &[String], current: usize) -> Option<usize> {
    let l = look(ui);
    let label = text(ui, name, regular(14.0), l.text, 20.0);
    ui.add_space(6.0);
    let mut chosen = None;
    let width = ui.available_width();
    egui::ComboBox::from_id_salt(name)
        .width(width)
        .height(320.0)
        .selected_text(items.get(current).map_or("", String::as_str))
        .icon(|ui, rect, state, _| {
            let colour = state.fg_stroke.color;
            icon(ui.painter(), rect.center(), 16.0, icons::DOWN, colour);
        })
        .show_ui(ui, |ui| {
            for (i, item) in items.iter().enumerate() {
                let size = vec2(ui.available_width(), 34.0);
                let (rect, r) = ui.allocate_exact_size(size, Sense::click());
                let on = i == current;
                r.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, on, item));
                let (back, ink, font) = if on {
                    (l.pick, l.on_pick, semi(14.0))
                } else {
                    (touch(l, &r), l.text, regular(14.0))
                };
                ui.painter().rect_filled(rect, CONTROL - 4, back);
                let at = pos2(rect.left() + 10.0, rect.center().y);
                ui.painter().text(at, Align2::LEFT_CENTER, item, font, ink);
                if on {
                    let at = pos2(rect.right() - 18.0, rect.center().y);
                    icon(ui.painter(), at, 18.0, icons::CHECK, ink);
                }
                ring(ui, &r, rect.shrink(3.0), CONTROL - 7);
                if r.clicked() {
                    ui.close(); // egui does it by itself only for a mouse
                    if !on {
                        chosen = Some(i);
                    }
                }
            }
        })
        .response
        .labelled_by(label.id);
    chosen
}

/// A tile with the shape the picture gets, four in a row.
pub fn shape(ui: &mut Ui, row: f32, name: &str, ratio: f32, on: bool) -> Response {
    let l = look(ui);
    let width = (row - 12.0) / 4.0;
    let (rect, r) = ui.allocate_exact_size(vec2(width.floor(), 64.0), Sense::click());
    r.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, on, name));
    ring(ui, &r, rect.shrink(2.0), CONTROL - 2);
    let rect = pressed(ui, &r, rect);
    let (back, ink, font) = if on {
        (l.pick, l.on_pick, semi(12.0))
    } else if r.hovered() {
        (l.hover, l.text, regular(12.0))
    } else {
        (Color32::TRANSPARENT, l.text2, regular(12.0))
    };
    let p = ui.painter();
    p.rect_filled(rect, CONTROL, back);
    let size = vec2(26.0f32.min(26.0 * ratio), 26.0f32.min(26.0 / ratio)).round();
    let body = Rect::from_center_size(pos2(rect.center().x, rect.top() + 24.0), size);
    let fill = if on { ink } else { Color32::TRANSPARENT };
    p.rect(body, 2, fill, Stroke::new(1.6, ink), StrokeKind::Inside);
    let at = pos2(rect.center().x, rect.bottom() - 13.0);
    p.text(at, Align2::CENTER_CENTER, name, font, ink);
    r.on_hover_cursor(CursorIcon::PointingHand)
}

/// A place in the deck that opens a panel. Returns what to paint there.
pub fn tool(
    ui: &mut Ui,
    rect: Rect,
    name: &str,
    open: bool,
    loud: bool,
) -> (Response, Rect, Color32) {
    let l = look(ui);
    let on = ui.is_enabled();
    let r = ui.allocate_rect(rect, Sense::click());
    r.widget_info(|| WidgetInfo::selected(WidgetType::Button, on, open, name));
    ring(ui, &r, rect.shrink(2.0), CONTROL - 2);
    let rect = pressed(ui, &r, rect);
    let (back, ink) = match (open, loud) {
        _ if !on => (Color32::TRANSPARENT, l.off),
        (true, true) => (l.accent, l.on_accent),
        (true, false) => (l.pick, l.on_pick),
        _ => (touch(l, &r), l.text),
    };
    ui.painter().rect_filled(rect, CONTROL, back);
    (r.on_hover_cursor(CursorIcon::PointingHand), rect, ink)
}

pub fn tag(ui: &mut Ui, kind: Option<Mark>, words: &str) {
    let l = look(ui);
    let tone = kind.map(|m| tone_of(l, m));
    let ink = tone.map_or(l.text2, |t| t.text);
    let font = if tone.is_some() {
        semi(13.0)
    } else {
        regular(13.0)
    };
    let galley = lay(ui, words, font, ink, f32::INFINITY, 18.0);
    let left = if kind.is_some() { 29.0 } else { 11.0 };
    let size = vec2(galley.size().x + left + 11.0, 26.0);
    let (rect, r) = ui.allocate_exact_size(size, Sense::hover());
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, words));
    let p = ui.painter();
    let (back, line) = tone.map_or((Color32::TRANSPARENT, l.edge), |t| (t.back, t.line));
    p.rect(rect, 13, back, Stroke::new(1.0, line), StrokeKind::Inside);
    if let (Some(m), Some(t)) = (kind, tone) {
        let at = pos2(rect.left() + 15.0, rect.center().y);
        mark(p, at, 16.0, m, t.mark, t.back, 0.0);
    }
    let at = pos2(rect.left() + left, rect.center().y - galley.size().y / 2.0);
    p.galley(at, galley, ink);
}

/// A box with a soft shadow and a line around it, for things that float.
pub fn float(
    p: &Painter,
    rect: Rect,
    corner: CornerRadius,
    back: Color32,
    line: Color32,
    l: &Look,
) {
    let shadow = Shadow {
        offset: [0, 10],
        blur: 28,
        spread: 0,
        color: l.shadow,
    };
    p.add(shadow.as_shape(rect, corner));
    let stroke = Stroke::new(1.0, line);
    p.add(RectShape::new(
        rect,
        corner,
        back,
        stroke,
        StrokeKind::Outside,
    ));
}

/// The delay's parts in ms: phone, network, this PC, waiting for OBS.
pub type Parts = [Option<f64>; 4];

pub fn part_colour(l: &Look, i: usize) -> Color32 {
    l.parts[i % 3]
}

/// The engraved scale: 50 lines of 2 ms each, with the limit at 60.
pub fn delay(p: &Painter, rect: Rect, parts: Option<&Parts>, line: f32, l: &Look, behind: Color32) {
    let mut ends = [0.0; 4];
    let mut sum = 0.0;
    for (end, part) in ends.iter_mut().zip(parts.unwrap_or(&[None; 4])) {
        sum += part.unwrap_or(0.0);
        *end = sum;
    }
    let mid = rect.center().y;
    let gap = (rect.width() - line) / 49.0;
    for i in 0..50 {
        let ms = 2.0 * i as f64 + 1.0;
        let (high, colour) = match ends.iter().position(|&end| ms < end) {
            None => (7.0, l.line),
            Some(k) => {
                let past = ms > 60.0;
                let high = match (past, k == 3) {
                    (true, false) => rect.height(),
                    (true, true) => 16.0,
                    (false, false) => 18.0,
                    (false, true) => 9.0,
                };
                let colour = if past {
                    l.warning.mark
                } else {
                    part_colour(l, k)
                };
                (high, colour)
            }
        };
        let x = rect.left() + line / 2.0 + i as f32 * gap;
        let body = Rect::from_center_size(pos2(x, mid), vec2(line, high));
        let mut shape = RectShape::filled(body, 0, colour);
        shape.round_to_pixels = Some(false); // even gaps matter more than sharp sides
        p.add(shape);
    }
    let x = rect.left() + rect.width() * 0.6 - 1.0;
    let limit = Rect::from_x_y_ranges(x - 1.0..=x + 1.0, rect.top() - 4.0..=rect.bottom() + 2.0);
    p.rect_filled(limit.expand2(vec2(2.0, 0.0)), 0, behind);
    p.rect_filled(limit, 0, l.text);
}

/// "48 ms" in the wide font, standing on this point.
pub fn number(p: &Painter, at: Pos2, ms: Option<f64>, size: f32, colour: Color32) {
    let mut x = at.x;
    let words = ms.map_or("–".into(), |v| format!("{v:.0}"));
    for (text, size, tight) in [(words.as_str(), size, -0.03), ("ms", size * 0.42, 0.0)] {
        let mut format = egui::TextFormat::simple(wide(size), colour);
        format.extra_letter_spacing = tight * size;
        let galley = p.layout_job(egui::text::LayoutJob::simple_format(text.into(), format));
        let row = &galley.rows[0];
        let base = row.pos.y + row.glyphs.first().map_or(0.0, |g| g.pos.y);
        let width = galley.size().x;
        p.galley(pos2(x, at.y - base), galley, colour);
        x += width + size * 0.09;
    }
}
