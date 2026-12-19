use std::f32::consts::{FRAC_PI_2, TAU};
use std::sync::Arc;

use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{Align2, Color32, CursorIcon, Galley, Pos2, Rect, Response, Role, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, pos2, vec2};

use crate::icons;
use crate::theme::{BODY, Face, MONO, SMALL, TINY, Theme, font, pick};

pub const RADIUS: f32 = 6.0;
pub const DOTS: &str = "\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}";

pub type Style = (f32, Face, Color32);

fn job(s: &str, style: Style) -> LayoutJob {
    let (size, face, color) = style;
    let heading = size >= 18.0 && !matches!(face, Face::Mono | Face::MonoMedium);
    let format = TextFormat { extra_letter_spacing: pick(heading, -0.012 * size, 0.0), ..TextFormat::simple(font(size, face), color) };

    LayoutJob::single_section(s.to_string(), format)
}

fn galley(ui: &Ui, s: &str, style: Style, max: f32) -> Arc<Galley> {
    let mut job = job(s, style);
    if max.is_finite() {
        job.wrap = TextWrapping::truncate_at_width(max.max(8.0));
    }

    ui.fonts_mut(|f| f.layout_job(job))
}

pub fn width(ui: &Ui, s: &str, size: f32, face: Face) -> f32 {
    galley(ui, s, (size, face, Color32::WHITE), f32::INFINITY).size().x
}

pub fn fit(ui: &Ui, at: Pos2, align: Align2, s: &str, style: Style, max: f32) -> Rect {
    let g = galley(ui, s, style, max);
    let rect = align.anchor_size(at, g.size());
    ui.painter().galley(pos2(rect.min.x.round(), rect.min.y.round()), g, style.2);

    rect
}

pub fn left(ui: &Ui, x: f32, y: f32, s: &str, style: Style) -> Rect {
    fit(ui, pos2(x, y), Align2::LEFT_CENTER, s, style, f32::INFINITY)
}

pub fn right(ui: &Ui, x: f32, y: f32, s: &str, style: Style) -> Rect {
    fit(ui, pos2(x, y), Align2::RIGHT_CENTER, s, style, f32::INFINITY)
}

pub fn center(ui: &Ui, at: Pos2, s: &str, style: Style) -> Rect {
    fit(ui, at, Align2::CENTER_CENTER, s, style, f32::INFINITY)
}

pub fn row(ui: &mut Ui, height: f32) -> Rect {
    ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover()).0
}

pub fn line(ui: &mut Ui, height: f32, s: &str, style: Style) -> Rect {
    let rect = row(ui, height);

    fit(ui, rect.left_center(), Align2::LEFT_CENTER, s, style, rect.width())
}

pub fn title(ui: &mut Ui, th: &Theme, s: &str) -> Rect {
    let rect = row(ui, 32.0);
    left(ui, rect.left(), rect.center().y, s, (20.0, Face::Bold, th.text));

    rect
}

pub fn label(ui: &mut Ui, th: &Theme, s: &str) -> Rect {
    let rect = row(ui, 26.0);
    left(ui, rect.left(), rect.top() + 10.0, s, (BODY, Face::Medium, th.text));

    rect
}

fn wrapped(ui: &Ui, s: &str, size: f32, color: Color32, max: f32) -> Arc<Galley> {
    let mut job = job(s, (size, Face::Regular, color));
    job.wrap.max_width = max;
    job.sections[0].format.line_height = Some((size * 1.5).round());

    ui.fonts_mut(|f| f.layout_job(job))
}

pub fn note_height(ui: &Ui, s: &str, max: f32) -> f32 {
    wrapped(ui, s, SMALL, Color32::WHITE, max - 24.0).size().y
}

pub fn para(ui: &mut Ui, s: &str, size: f32, color: Color32) -> Rect {
    let g = wrapped(ui, s, size, color, ui.available_width());
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y), Sense::hover());
    ui.painter().galley(rect.min, g, color);

    rect
}

pub fn indented(ui: &mut Ui, by: f32, s: &str, color: Color32) -> Rect {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().interact_size.y = 0.0;
        ui.add_space(by);
        para(ui, s, SMALL, color)
    })
    .inner
}

pub fn note(ui: &mut Ui, icon: &str, ink: Color32, s: &str, color: Color32) {
    let text = indented(ui, 24.0, s, color);
    icons::draw(ui.painter(), text.min + vec2(-16.0, 10.0), 15.0, icon, ink);
}

pub fn rule(ui: &mut Ui, th: &Theme) {
    let rect = row(ui, 1.0);
    ui.painter().rect_filled(rect, 0.0, th.line);
}

pub fn hline(ui: &Ui, x0: f32, x1: f32, y: f32, color: Color32) {
    ui.painter().rect_filled(Rect::from_min_max(pos2(x0, y), pos2(x1, y + 1.0)), 0.0, color);
}

pub fn vline(ui: &Ui, x: f32, y0: f32, y1: f32, color: Color32) {
    ui.painter().rect_filled(Rect::from_min_max(pos2(x, y0), pos2(x + 1.0, y1)), 0.0, color);
}

pub fn section(ui: &mut Ui, th: &Theme, s: &str) {
    let rect = row(ui, 32.0);
    let y = rect.center().y;
    let end = left(ui, rect.left(), y, s, (TINY, Face::Medium, th.dim)).right();
    hline(ui, end + 12.0, rect.right(), y.round(), th.line);
}

pub fn fact(ui: &mut Ui, th: &Theme, name: &str, value: &str, face: Face) -> Rect {
    let rect = row(ui, 28.0);
    let y = rect.center().y;
    let end = left(ui, rect.left(), y, name, (BODY, Face::Regular, th.soft)).right();
    fit(ui, rect.right_center(), Align2::RIGHT_CENTER, value, (BODY, face, th.text), rect.right() - end - 16.0);

    rect
}

pub fn path_fact(ui: &mut Ui, th: &Theme, name: &str, path: &str) -> Rect {
    let rect = row(ui, 28.0);
    let y = rect.center().y;
    let end = left(ui, rect.left(), y, name, (BODY, Face::Regular, th.soft)).right();
    let text = path_text(ui, path, BODY, Face::Mono, rect.right() - end - 16.0);
    let spot = right(ui, rect.right(), y, &text, (BODY, Face::Mono, th.text));
    full_tip(ui, spot, path, &text);

    rect
}

pub fn full_tip(ui: &Ui, rect: Rect, full: &str, shown: &str) {
    if full == shown {
        return;
    }

    let resp = ui.interact(rect, ui.scope_id().with(("full", full)), Sense::hover());
    let _ = resp.on_hover_text(full);
}

pub fn path_text(ui: &Ui, path: &str, size: f32, face: Face, max: f32) -> String {
    let fits = |text: &str| width(ui, text, size, face) <= max;
    if fits(path) {
        return path.to_string();
    }

    let sep = pick(path.contains('\\') && !path.contains('/'), "\\", "/");
    let parts: Vec<&str> = path.split(sep).collect();
    let count = parts.len();
    let lead = usize::from(parts[0].is_empty());
    let mut tries: Vec<(usize, usize)> = (1..count).flat_map(|tail| (lead..=lead + 2).map(move |head| (head.max(1), tail))).filter(|(head, tail)| head + tail < count).collect();
    tries.sort_by_key(|&(head, tail)| (std::cmp::Reverse(head + tail), head <= lead, std::cmp::Reverse(tail)));
    tries.dedup();
    let joined = tries.into_iter().map(|(head, tail)| format!("{}{sep}\u{2026}{sep}{}", parts[..head].join(sep), parts[count - tail..].join(sep)));
    if let Some(text) = joined.into_iter().find(|t| fits(t)) {
        return text;
    }

    let chars: Vec<char> = path.chars().collect();
    let cut = |keep: usize| -> String {
        let back = keep - keep / 2;
        chars[..keep / 2].iter().chain(['\u{2026}'].iter()).chain(chars[chars.len() - back..].iter()).collect()
    };

    (2..chars.len()).rev().map(cut).find(|t| fits(t)).unwrap_or_else(|| "\u{2026}".into())
}

pub fn hand(resp: Response, enabled: bool) -> Response {
    match enabled {
        true => resp.on_hover_cursor(CursorIcon::PointingHand),
        false => resp,
    }
}

pub fn speak(resp: &Response, role: Role, enabled: bool, label: &str, selected: Option<bool>) {
    match selected {
        Some(on) => resp.widget_info(|| WidgetInfo::selected(role, enabled, on, label)),
        None => resp.widget_info(|| WidgetInfo::labeled(role, enabled, label)),
    }
}

pub fn click(ui: &Ui, rect: Rect, salt: impl std::hash::Hash + std::fmt::Debug) -> Response {
    let resp = hand(ui.interact(rect, ui.scope_id().with(salt), Sense::click()), true);
    focus_ring(ui, rect, &resp);

    resp
}

pub fn focus_ring(ui: &Ui, rect: Rect, resp: &Response) {
    if !resp.has_focus() {
        return;
    }

    let color = ui.visuals().widgets.inactive.fg_stroke.color;
    ui.painter().rect_stroke(rect, RADIUS, Stroke::new(1.5, color), StrokeKind::Inside);
    reveal(ui, rect, resp);
}

fn reveal(ui: &Ui, rect: Rect, resp: &Response) {
    if resp.gained_focus() && !ui.clip_rect().contains_rect(rect) {
        ui.scroll_to_rect(rect.expand(12.0), None);
    }
}

pub fn pickable(ui: &Ui, th: &Theme, rect: Rect, on: bool, resp: &Response) {
    if on {
        ui.painter().rect_filled(rect, RADIUS, th.pick);
        return;
    }

    if resp.hovered() {
        ui.painter().rect_filled(rect, RADIUS, th.pick.gamma_multiply(0.5));
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Main,
    Plain,
    Bare,
    Danger,
}

pub struct Button<'a> {
    label: &'a str,
    icon: Option<&'a str>,
    kind: Kind,
    enabled: bool,
}

impl<'a> Button<'a> {
    pub fn new(label: &'a str, kind: Kind) -> Button<'a> {
        Button { label, icon: None, kind, enabled: true }
    }

    pub fn icon(mut self, icon: &'a str) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    fn content(&self, ui: &Ui) -> f32 {
        width(ui, self.label, BODY, Face::Medium) + pick(self.icon.is_some(), 23.0, 0.0)
    }

    pub fn wide(&self, ui: &Ui) -> f32 {
        (self.content(ui) + 34.0).round()
    }

    pub fn show(self, ui: &mut Ui, th: &Theme, height: f32) -> Response {
        let size = vec2(self.wide(ui), height);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());

        self.at(ui, th, rect)
    }

    pub fn fill(self, ui: &mut Ui, th: &Theme, height: f32) -> Response {
        let rect = row(ui, height);

        self.at(ui, th, rect)
    }

    pub fn at(self, ui: &Ui, th: &Theme, rect: Rect) -> Response {
        let sense = pick(self.enabled, Sense::click(), Sense::hover());
        let resp = hand(ui.interact(rect, ui.scope_id().with(("button", self.label)), sense), self.enabled);
        let hot = resp.hovered() && self.enabled;
        let down = resp.is_pointer_button_down_on() && self.enabled;
        let (fill, edge, ink) = self.colors(th, hot, down);
        ui.painter().rect(rect, RADIUS, fill, Stroke::new(1.0, edge), StrokeKind::Inside);
        focus_ring(ui, rect, &resp);
        speak(&resp, Role::Button, self.enabled, self.label, None);

        let mut x = rect.center().x - self.content(ui) / 2.0;
        if let Some(icon) = self.icon {
            icons::draw(ui.painter(), pos2(x + 8.0, rect.center().y), 16.0, icon, ink);
            x += 23.0;
        }

        left(ui, x, rect.center().y, self.label, (BODY, Face::Medium, ink));

        resp
    }

    fn colors(&self, th: &Theme, hot: bool, down: bool) -> (Color32, Color32, Color32) {
        let clear = Color32::TRANSPARENT;
        match (self.kind, self.enabled) {
            (Kind::Bare, false) => (clear, clear, th.dim),
            (_, false) => (th.nav, th.line, th.dim),
            (Kind::Main, true) => {
                let fill = pick(down, th.solid_down, pick(hot, th.solid_hot, th.solid));

                (fill, fill, th.ink)
            }
            (Kind::Plain, true) => (pick(down, th.rim, pick(hot, th.pick, th.raised)), th.rim, th.text),
            (Kind::Danger, true) => (pick(hot || down, th.wash_bad, th.raised), pick(down, th.bad, th.rim), th.bad),
            (Kind::Bare, true) => (pick(down, th.rim, pick(hot, th.pick, clear)), clear, pick(hot, th.text, th.soft)),
        }
    }
}

pub fn link(ui: &Ui, th: &Theme, at: Pos2, align: Align2, s: &str) -> Response {
    let size = vec2(width(ui, s, BODY, Face::Medium), 24.0);
    let rect = align.anchor_size(at, size);
    let resp = hand(ui.interact(rect, ui.scope_id().with(("link", s)), Sense::click()), true);
    left(ui, rect.left(), rect.center().y, s, (BODY, Face::Medium, pick(resp.hovered(), th.accent_hot, th.accent)));
    focus_ring(ui, rect.expand2(vec2(5.0, 0.0)), &resp);
    speak(&resp, Role::Link, true, s, None);

    resp
}

pub fn icon_button(ui: &Ui, th: &Theme, at: Pos2, size: f32, icon: &str, tip: &str) -> Response {
    icon_hit(ui, th, at, size, icon, tip, Sense::click())
}

pub fn icon_hit(ui: &Ui, th: &Theme, at: Pos2, size: f32, icon: &str, tip: &str, sense: Sense) -> Response {
    let rect = Rect::from_center_size(at, Vec2::splat(28.0));
    let resp = hand(ui.interact(rect, ui.scope_id().with(("icon", tip)), sense), true);
    focus_ring(ui, rect, &resp);
    speak(&resp, Role::Button, true, tip, None);
    if resp.hovered() {
        ui.painter().rect_filled(rect, RADIUS, th.pick);
    }

    icons::draw(ui.painter(), at, size, icon, pick(resp.hovered(), th.text, th.soft));

    resp.on_hover_text(tip)
}

pub fn copy_button(ui: &Ui, th: &Theme, at: Pos2, what: &str, value: &str) -> bool {
    let id = ui.scope_id().with(("copied", what));
    let now = ui.input(|i| i.time);
    let since = ui.data(|d| d.get_temp::<f64>(id)).filter(|t| now - t < COPIED_FOR);
    if since.is_some() {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
        let rect = Rect::from_center_size(at, Vec2::splat(28.0));
        let resp = ui.interact(rect, ui.scope_id().with(("icon", what)), Sense::click());
        focus_ring(ui, rect, &resp);
        speak(&resp, Role::Button, true, &format!("{what}, copied"), None);
        icons::draw(ui.painter(), at, 15.0, "check", th.good);
        let _ = resp.on_hover_text("Copied");
        return false;
    }

    let hit = icon_button(ui, th, at, 15.0, "copy", what).clicked();
    if hit {
        ui.ctx().copy_text(value.to_string());
        ui.data_mut(|d| d.insert_temp(id, now));
    }

    hit
}

const COPIED_FOR: f64 = 1.6;

pub fn tag(ui: &Ui, th: &Theme, at: Pos2, icon: &str, s: &str, ink: Color32) -> Rect {
    let wide = width(ui, s, TINY, Face::Medium) + pick(icon.is_empty(), 14.0, 30.0);
    let rect = Rect::from_min_size(pos2(at.x, at.y - 10.0), vec2(wide, 20.0));
    ui.painter().rect(rect, 4.0, th.nav, Stroke::new(1.0, th.line), StrokeKind::Inside);
    let mut x = rect.left() + 7.0;
    if !icon.is_empty() {
        icons::draw(ui.painter(), pos2(x + 6.0, rect.center().y), 12.0, icon, ink);
        x += 16.0;
    }

    left(ui, x, rect.center().y, s, (TINY, Face::Medium, ink));

    rect
}

pub struct Field<'a> {
    value: &'a mut String,
    hint: &'a str,
    icon: Option<&'a str>,
    suffix: &'a str,
    password: bool,
    size: f32,
    face: Face,
    rows: usize,
    error: bool,
}

impl<'a> Field<'a> {
    pub fn new(value: &'a mut String) -> Field<'a> {
        Field { value, hint: "", icon: None, suffix: "", password: false, size: BODY, face: Face::Regular, rows: 1, error: false }
    }

    pub fn hint(mut self, hint: &'a str) -> Self {
        self.hint = hint;
        self
    }

    pub fn icon(mut self, icon: &'a str) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn suffix(mut self, suffix: &'a str) -> Self {
        self.suffix = suffix;
        self
    }

    pub fn password(mut self) -> Self {
        self.password = true;
        self
    }

    pub fn mono(mut self, size: f32) -> Self {
        self.face = pick(size > 18.0, Face::MonoMedium, Face::Mono);
        self.size = size;
        self
    }

    pub fn rows(mut self, rows: usize) -> Self {
        self.rows = rows;
        self
    }

    pub fn error(mut self, error: bool) -> Self {
        self.error = error;
        self
    }

    pub fn fill(self, ui: &mut Ui, th: &Theme, height: f32) -> Response {
        let rect = row(ui, height);

        self.at(ui, th, rect)
    }

    pub fn at(self, ui: &mut Ui, th: &Theme, rect: Rect) -> Response {
        let back = ui.interact(rect, ui.scope_id().with(("field", self.hint, rect.min.x as i32, rect.min.y as i32)), Sense::CLICK);
        let shown_id = back.id.with("shown");
        let shown = self.password && !self.value.is_empty() && ui.data(|d| d.get_temp::<bool>(shown_id).unwrap_or(false));
        ui.painter().rect_filled(rect, RADIUS, pick(ui.is_enabled(), th.field, th.nav));

        let mut inner = rect.shrink2(vec2(12.0, pick(self.rows > 1, 10.0, 1.0)));
        if let Some(icon) = self.icon {
            icons::draw(ui.painter(), pos2(rect.left() + 18.0, rect.center().y), 15.0, icon, th.dim);
            inner.min.x += 22.0;
        }

        if !self.suffix.is_empty() {
            let mark = right(ui, inner.right(), rect.center().y, self.suffix, (BODY, Face::Mono, th.soft));
            inner.max.x = mark.left() - 10.0;
        }

        if self.password {
            inner.max.x -= 24.0;
        }

        let empty = self.value.is_empty();
        let edit = match self.rows > 1 {
            true => egui::TextEdit::multiline(self.value).desired_rows(self.rows),
            false => egui::TextEdit::singleline(self.value).align(egui::Align2::LEFT_CENTER),
        };
        let edit = edit
            .hint_text(egui::RichText::new(self.hint).color(th.dim).font(font(self.size, self.face)))
            .password(self.password && !shown)
            .font(font(self.size, self.face))
            .text_color(th.text)
            .margin(egui::Margin::ZERO)
            .frame(egui::Frame::NONE)
            .desired_width(inner.width());
        let resp = ui.put(inner, edit);
        if back.clicked() {
            resp.request_focus();
        }

        if self.password && !empty {
            let spot = pos2(rect.right() - 20.0, rect.center().y);
            let tip = pick(shown, "Hide password", "Show password");
            let hit = hand(ui.interact(Rect::from_center_size(spot, Vec2::splat(28.0)), back.id.with("eye"), Sense::CLICK), true);
            icons::draw(ui.painter(), spot, 16.0, pick(shown, "eye-off", "eye"), pick(hit.hovered(), th.text, th.soft));
            if hit.on_hover_text(tip).clicked() {
                ui.data_mut(|d| d.insert_temp(shown_id, !shown));
            }
        }

        if empty {
            ui.data_mut(|d| d.remove::<bool>(shown_id));
        }

        let edge = match (self.error, resp.has_focus()) {
            (true, _) => th.bad,
            (false, true) => th.soft,
            (false, false) => th.rim,
        };
        ui.painter().rect_stroke(rect, RADIUS, Stroke::new(1.0, edge), StrokeKind::Inside);
        reveal(ui, rect, &resp);

        resp
    }
}

pub fn focus_if_idle(ui: &Ui, resp: &Response) {
    if !resp.lost_focus() && ui.memory(|m| m.focused()).is_none() {
        resp.request_focus();
    }
}

pub fn entered(ui: &Ui, resp: &Response) -> bool {
    resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
}

pub fn segments<T: Copy + PartialEq>(ui: &Ui, th: &Theme, rect: Rect, options: &[(T, &str)], value: &mut T) -> bool {
    let before = *value;
    let cell = rect.width() / options.len() as f32;
    ui.painter().rect(rect, RADIUS, th.field, Stroke::new(1.0, th.rim), StrokeKind::Inside);
    for (idx, (key, name)) in options.iter().enumerate() {
        let spot = Rect::from_min_size(pos2(rect.left() + idx as f32 * cell, rect.top()), vec2(cell, rect.height()));
        let resp = click(ui, spot, ("segment", options[0].1, idx));
        if resp.clicked() {
            *value = *key;
        }

        let on = *value == *key;
        speak(&resp, Role::RadioButton, true, name, Some(on));
        if on {
            ui.painter().rect(spot.shrink(2.0), RADIUS - 2.0, th.chosen, Stroke::new(1.0, th.rim), StrokeKind::Inside);
        }

        if !on && resp.hovered() {
            ui.painter().rect_filled(spot.shrink(2.0), RADIUS - 2.0, th.pick.gamma_multiply(0.6));
        }

        center(ui, spot.center(), name, (BODY, Face::Medium, pick(on || resp.hovered(), th.text, th.soft)));
    }

    before != *value
}

pub fn check(ui: &mut Ui, th: &Theme, on: &mut bool, s: &str) -> Response {
    let rect = row(ui, 26.0);
    let wide = width(ui, s, BODY, Face::Regular) + 26.0;
    let hit = Rect::from_min_size(rect.min, vec2(wide.min(rect.width()), rect.height()));
    let mut resp = hand(ui.interact(hit, ui.scope_id().with(("check", s)), Sense::click()), true);
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }

    speak(&resp, Role::CheckBox, true, s, Some(*on));

    let mark = Rect::from_center_size(pos2(rect.left() + 8.0, rect.center().y), Vec2::splat(16.0));
    let lit = resp.hovered();
    let (fill, edge) = match *on {
        true => (th.solid, th.solid),
        false => (th.field, pick(lit, th.soft, th.dim)),
    };
    ui.painter().rect(mark, 4.0, fill, Stroke::new(1.0, edge), StrokeKind::Inside);
    if *on {
        icons::draw(ui.painter(), mark.center(), 12.0, "check", th.ink);
    }

    fit(ui, pos2(rect.left() + 26.0, rect.center().y), Align2::LEFT_CENTER, s, (BODY, Face::Regular, th.text), rect.width() - 26.0);
    focus_ring(ui, hit.expand2(vec2(5.0, 1.0)), &resp);

    resp
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Bad,
    Warn,
    Good,
}

pub fn notice(ui: &mut Ui, th: &Theme, tone: Tone, msg: &str) {
    let (fill, ink, icon) = match tone {
        Tone::Bad => (th.wash_bad, th.bad, "triangle-alert"),
        Tone::Warn => (th.wash_warn, th.accent, "triangle-alert"),
        Tone::Good => (th.wash_good, th.good, "check"),
    };
    egui::Frame::new().fill(fill).corner_radius(RADIUS).inner_margin(egui::Margin::symmetric(12, 10)).show(ui, |ui| note(ui, icon, ink, msg, th.text));
}

pub fn spinner(ui: &Ui, th: &Theme, at: Pos2, radius: f32) {
    let time = ui.input(|i| i.time) as f32;
    let turn = |i: usize| {
        let angle = time * 4.0 - FRAC_PI_2 + i as f32 * TAU / 39.0;

        at + vec2(angle.cos(), angle.sin()) * radius
    };
    ui.painter().circle_stroke(at, radius, Stroke::new(1.5, th.rim));
    ui.painter().add(Shape::line((0..=24).map(turn).collect(), Stroke::new(1.5, th.solid)));
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
}

pub fn ticks(ui: &Ui, th: &Theme, rect: Rect, done: usize, gap: f32) {
    let step = (rect.width() + gap) / 10.0;
    for idx in 0..10 {
        let cell = Rect::from_min_size(pos2(rect.left() + idx as f32 * step, rect.top()), vec2(step - gap, rect.height()));
        ui.painter().rect_filled(cell, 1.0, pick(idx < done, th.solid, th.rim));
    }
}

pub fn progress(ui: &Ui, th: &Theme, rect: Rect, fraction: f32) {
    ui.painter().rect_filled(rect, 1.0, th.rim);
    let done = Rect::from_min_size(rect.min, vec2(rect.width() * fraction.clamp(0.0, 1.0), rect.height()));
    ui.painter().rect_filled(done, 1.0, th.solid);
}

pub fn chunks(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();

    chars.chunks(5).map(|part| part.iter().collect()).collect()
}

pub fn address(ui: &mut Ui, th: &Theme, text: &str, size: f32) {
    let groups = chunks(text);
    let glyph = width(ui, "0", size, Face::Mono);
    let step = (glyph * 5.0 + size * 0.68).round();
    let tall = (size * 1.74).round();
    let per_row = (((ui.available_width() + size * 0.68) / step) as usize).clamp(1, 10);
    let rect = row(ui, groups.len().div_ceil(per_row) as f32 * tall);
    for (idx, part) in groups.iter().enumerate() {
        let y = rect.top() + ((idx / per_row) as f32 + 0.5) * tall;
        left(ui, rect.left() + (idx % per_row) as f32 * step, y, part, (size, Face::Mono, th.text));
    }
}

pub fn copy_block(ui: &mut Ui, th: &Theme, name: &str, value: &str) -> bool {
    let head = row(ui, 28.0);
    left(ui, head.left(), head.center().y, name, (SMALL, Face::Regular, th.soft));
    let hit = copy_button(ui, th, pos2(head.right() - 8.0, head.center().y), &format!("Copy {}", name.to_lowercase()), value);
    address(ui, th, value, MONO);
    ui.add_space(12.0);

    hit
}

pub fn dot(ui: &Ui, at: Pos2, color: Color32) {
    ui.painter().circle_filled(at, 3.0, color);
}

pub fn short(addr: &str) -> String {
    if addr.len() <= 15 || !addr.is_ascii() {
        return addr.to_string();
    }

    format!("{}\u{2026}{}", &addr[..6], &addr[addr.len() - 6..])
}

pub fn node_host(url: &str) -> String {
    let bare = url.split("://").last().unwrap_or(url);

    bare.split(['/', '?', '#']).next().unwrap_or_default().rsplit('@').next().unwrap_or_default().to_string()
}

pub fn pane(ui: &mut Ui, rect: Rect, salt: &str, pad: Vec2, add: impl FnOnce(&mut Ui)) {
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect).id_salt(salt), |ui| {
        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        egui::ScrollArea::vertical().id_salt(salt).auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let frame = egui::Frame::NONE.inner_margin(egui::Margin::symmetric(pad.x as i8, pad.y as i8));
            frame.show(ui, |ui| {
                ui.set_width(ui.available_width());
                add(ui);
            });
        });
    });
}

pub fn narrow(ui: &mut Ui, max: f32, add: impl FnOnce(&mut Ui)) {
    let width = ui.available_width().min(max);
    ui.vertical(|ui| {
        ui.set_width(width);
        add(ui);
    });
}

pub fn rail(ui: &Ui, th: &Theme, rect: Rect, wide: f32, least: f32) -> (Rect, Option<Rect>) {
    if rect.width() < wide + least {
        return (rect, None);
    }

    let edge = (rect.right() - wide).round();
    let side = Rect::from_min_max(pos2(edge, rect.top()), rect.max);
    vline(ui, edge, rect.top(), rect.bottom(), th.line);

    (Rect::from_min_max(rect.min, pos2(edge, rect.bottom())), Some(side))
}

pub fn footer(ui: &mut Ui, th: &Theme, rect: Rect, tall: f32, pad: f32, add: impl FnOnce(&mut Ui)) -> Rect {
    let edge = (rect.bottom() - tall).round();
    let foot = Rect::from_min_max(pos2(rect.left(), edge), rect.max);
    ui.painter().rect_filled(foot, 0.0, th.nav);
    hline(ui, foot.left(), foot.right(), edge, th.line);
    ui.scope_builder(egui::UiBuilder::new().max_rect(foot.shrink2(vec2(pad, 0.0))).id_salt("footer"), |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        add(ui);
    });

    Rect::from_min_max(rect.min, pos2(rect.right(), edge))
}

pub fn modal(ui: &Ui, th: &Theme, salt: impl egui::AsIdSalt, width: f32, add: impl FnOnce(&mut Ui)) -> bool {
    let frame = egui::Frame::new().fill(th.nav).stroke(Stroke::new(1.0, th.rim)).corner_radius(8.0).inner_margin(28.0);
    let shade = Color32::from_black_alpha(pick(th.dark, 150, 70));
    let resp = egui::Modal::new(egui::Id::unique(salt)).frame(frame).backdrop_color(shade).show(ui.ctx(), |ui| {
        ui.set_width(width);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        add(ui);
    });

    resp.should_close()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn address_groups_keep_every_character() {
        let raw = "4".to_string() + &"abcd".repeat(23) + "12";
        let groups = chunks(&raw);
        assert_eq!(groups.len(), 19);
        assert_eq!(groups.concat(), raw);
    }

    #[test]
    fn long_paths_keep_the_file_name() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
            let path = "/home/someone/a very long folder name/another long folder/more nesting here/wallets/house deposit.hollow";
            let short = path_text(ui, path, BODY, Face::Mono, 360.0);
            assert!(short.starts_with("/home/") && short.ends_with("/house deposit.hollow") && short.contains('\u{2026}'), "{short}");
            assert!(width(ui, &short, BODY, Face::Mono) <= 360.0);
            let windows = r"C:\Users\someone\AppData\Roaming\Hollow\wallets\everyday.hollow";
            assert!(path_text(ui, windows, BODY, Face::Mono, 260.0).ends_with("\\everyday.hollow"));
            let tiny = path_text(ui, path, BODY, Face::Mono, 120.0);
            assert!(tiny.ends_with(".hollow") && width(ui, &tiny, BODY, Face::Mono) <= 120.0, "{tiny}");
            assert_eq!(path_text(ui, "/tmp/w", BODY, Face::Mono, 300.0), "/tmp/w");
            let folder = "/home/someone/Documents/Finances/Haushalt und Renovierung 2027/Monero wallets/Familie Øster-Ægidius";
            assert_eq!(path_text(ui, folder, BODY, Face::Mono, 300.0), "/home/\u{2026}/Familie Øster-Ægidius");
        });
    }

    #[test]
    fn node_display_omits_private_url_parts() {
        assert_eq!(node_host("https://user:pass@example.org:18081/private?a=1"), "example.org:18081");
    }
}
