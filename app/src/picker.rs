use std::path::Path;

use egui::{Rect, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

use crate::app::Ctx;
use crate::icons;
use crate::looks::{ACCENTS, ICONS, Look};
use crate::theme::{BODY, Face, SMALL, pick, rgb};
use crate::widgets::{self, Button, Kind, RADIUS};

const COLS: usize = 10;

pub fn grid(ui: &mut Ui, cx: &Ctx, look: &mut Look) -> bool {
    let th = cx.th;
    let before = look.clone();
    let cell = (ui.available_width() / COLS as f32).min(46.0);
    let rect = widgets::row(ui, cell * ICONS.len().div_ceil(COLS) as f32);
    for (idx, (icon, name)) in ICONS.iter().enumerate() {
        let min = rect.min + vec2((idx % COLS) as f32 * cell, (idx / COLS) as f32 * cell);
        let spot = Rect::from_min_size(min, Vec2::splat(cell)).shrink(2.0);
        let resp = widgets::click(ui, spot, ("look", icon));
        let on = look.icon == *icon;
        widgets::speak(&resp, egui::Role::RadioButton, true, name, Some(on));
        widgets::pickable(ui, &th, spot, on, &resp);
        if on {
            ui.painter().rect_stroke(spot, RADIUS, Stroke::new(1.0, th.rim), StrokeKind::Inside);
        }

        icons::draw(ui.painter(), spot.center(), 20.0, icon, pick(on, cx.wallet_ink(look, true), pick(resp.hovered(), th.text, th.soft)));
        if resp.on_hover_text(*name).clicked() {
            look.icon = icon.to_string();
        }
    }

    if cx.settings.accents {
        ui.add_space(14.0);
        accents(ui, cx, look);
    }

    *look != before
}

fn accents(ui: &mut Ui, cx: &Ctx, look: &mut Look) {
    let th = cx.th;
    let rect = widgets::row(ui, 30.0);
    let y = rect.center().y;
    let mut x = widgets::left(ui, rect.left(), y, "Accent", (BODY, Face::Regular, th.soft)).right() + 28.0;
    let choices = std::iter::once(("None", th.dim)).chain(ACCENTS.iter().map(|(name, dark, light)| (*name, rgb(pick(th.dark, *dark, *light)))));
    for (name, color) in choices {
        let on = look.accent.as_deref().unwrap_or("None") == name;
        let spot = Rect::from_center_size(pos2(x, y), Vec2::splat(26.0));
        let resp = widgets::click(ui, spot, ("accent", name)).on_hover_text(name);
        widgets::speak(&resp, egui::Role::RadioButton, true, &format!("Accent {name}"), Some(on));
        match name {
            "None" => {
                ui.painter().circle_stroke(spot.center(), 7.0, Stroke::new(1.5, color));
            }
            _ => {
                ui.painter().circle_filled(spot.center(), 8.0, color);
            }
        }

        if on {
            ui.painter().circle_stroke(spot.center(), 11.5, Stroke::new(1.5, th.text));
        }

        if resp.clicked() {
            look.accent = Some(name.to_string()).filter(|n| n != "None");
        }

        x += 32.0;
    }
}

pub fn dialog(ui: &Ui, cx: &mut Ctx, path: &Path, name: &str) -> bool {
    let th = cx.th;
    let mut done = false;
    let closed = widgets::modal(ui, &th, ("icon", path), 464.0, |ui| {
        widgets::title(ui, &th, "Wallet icon");
        widgets::para(ui, &format!("Shown next to {name} in the list and on its tab. It stays on this computer."), SMALL, th.soft);
        ui.add_space(16.0);
        let mut look = cx.look(path);
        if grid(ui, cx, &mut look) {
            cx.looks.set(&cx.home, path, look);
        }

        ui.add_space(22.0);
        done = Button::new("Done", Kind::Main).show(ui, &th, 36.0).clicked();
    });

    !done && !closed
}
