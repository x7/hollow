use std::path::PathBuf;

use egui::{Align2, Color32, Key, Sense, Stroke, Ui, pos2, vec2};

use crate::theme::{BODY, Face, Theme};
use crate::widgets::{self, Icon};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum WalletCommand {
    Send,
    Receive,
    NewAddress,
    Lock,
}

#[derive(Clone)]
pub enum Command {
    Wallet(WalletCommand),
    Switch(usize),
    Open(PathBuf),
    NewTab,
    Settings,
    Theme,
    Hide,
    LockAll,
}

pub struct Item {
    pub title: String,
    pub hint: String,
    pub command: Command,
}

impl Item {
    pub fn new(title: impl Into<String>, hint: impl Into<String>, command: Command) -> Item {
        Item { title: title.into(), hint: hint.into(), command }
    }
}

pub struct Palette {
    query: String,
    selected: usize,
    items: Vec<Item>,
}

const WIDTH: f32 = 560.0;
const ROW: f32 = 40.0;
const MAX_ROWS: usize = 8;

impl Palette {
    pub fn new(items: Vec<Item>) -> Palette {
        Palette { query: String::new(), selected: 0, items }
    }

    fn matches(&self) -> Vec<&Item> {
        let q = self.query.trim().to_lowercase();
        self.items.iter().filter(|it| q.is_empty() || fuzzy(&it.title.to_lowercase(), &q)).take(MAX_ROWS).collect()
    }

    pub fn show(&mut self, ui: &mut Ui, th: &Theme) -> Option<Option<Command>> {
        let ctx = ui.ctx().clone();
        let screen = ctx.content_rect();
        let backdrop = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("palette-dim")));
        backdrop.rect_filled(screen, 0.0, Color32::from_black_alpha(widgets_alpha(th)));

        let (up, down, enter, esc) = ctx.input_mut(|i| {
            let up = i.consume_key(egui::Modifiers::NONE, Key::ArrowUp);
            let down = i.consume_key(egui::Modifiers::NONE, Key::ArrowDown);
            let enter = i.consume_key(egui::Modifiers::NONE, Key::Enter);
            let esc = i.consume_key(egui::Modifiers::NONE, Key::Escape);
            (up, down, enter, esc)
        });
        if esc {
            return Some(None);
        }

        let count = self.matches().len();
        if down && count > 0 {
            self.selected = (self.selected + 1) % count;
        }

        if up && count > 0 {
            self.selected = (self.selected + count - 1) % count;
        }

        let mut picked = None;
        let pos = pos2(screen.center().x - WIDTH / 2.0, screen.top() + 96.0);
        let area = egui::Area::new(egui::Id::unique("palette")).order(egui::Order::Tooltip).fixed_pos(pos).show(&ctx, |ui| {
            let frame = egui::Frame::new().fill(th.card).stroke(Stroke::new(1.0, th.strong_line)).corner_radius(0.0).shadow(ui.ctx().global_style().visuals.window_shadow);
            frame.show(ui, |ui| {
                ui.set_width(WIDTH);
                picked = self.body(ui, th);
            });
        });

        let outside = ctx.input(|i| i.pointer.primary_clicked() && i.pointer.interact_pos().is_some_and(|p| !area.response.rect.contains(p)));
        if outside {
            return Some(None);
        }

        let chosen = self.matches().get(self.selected).map(|it| it.command.clone());
        if enter && chosen.is_some() {
            return Some(chosen);
        }

        picked.map(Some)
    }

    fn body(&mut self, ui: &mut Ui, th: &Theme) -> Option<Command> {
        ui.spacing_mut().item_spacing.y = 0.0;
        self.search(ui, th);
        widgets::divider(ui, th);
        let mut picked = None;
        let list = self.matches().into_iter().map(|it| (it.title.clone(), it.hint.clone(), it.command.clone())).collect::<Vec<_>>();
        egui::Frame::NONE.inner_margin(6.0).show(ui, |ui| {
            if list.is_empty() {
                ui.add_space(10.0);
                widgets::text(ui, "  Nothing matches", BODY, Face::Regular, th.faint);
                ui.add_space(10.0);
            }

            for (idx, (title, hint, command)) in list.into_iter().enumerate() {
                if self.row(ui, th, idx, &title, &hint) {
                    picked = Some(command);
                }
            }
        });
        picked
    }

    fn search(&mut self, ui: &mut Ui, th: &Theme) {
        ui.allocate_ui_with_layout(vec2(ui.available_width(), 52.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.add_space(16.0);
            let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            widgets::icon(ui.painter(), rect, Icon::Search, th.dim);
            let edit = egui::TextEdit::singleline(&mut self.query)
                .hint_text(egui::RichText::new("Type a command or a wallet name").color(th.faint))
                .font(crate::theme::font(BODY + 1.5, Face::Regular))
                .frame(egui::Frame::NONE)
                .desired_width(f32::INFINITY);
            let resp = ui.add(edit);
            resp.request_focus();
            if resp.changed() {
                self.selected = 0;
            }
        });
    }

    fn row(&mut self, ui: &mut Ui, th: &Theme, idx: usize, title: &str, hint: &str) -> bool {
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
        if resp.hovered() && ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO) {
            self.selected = idx;
        }

        let on = idx == self.selected;
        if on {
            ui.painter().rect_filled(rect, 0.0, th.hover);
        }

        let color = match on {
            true => th.text,
            false => th.dim,
        };
        let g = widgets::galley(ui, title, BODY, Face::Medium, color);
        widgets::paint(ui.painter(), pos2(rect.left() + 14.0, rect.center().y), Align2::LEFT_CENTER, g);
        let g = widgets::galley(ui, hint, crate::theme::SMALL, Face::Regular, th.faint);
        widgets::paint(ui.painter(), pos2(rect.right() - 12.0, rect.center().y), Align2::RIGHT_CENTER, g);

        widgets::hand(resp, true).clicked()
    }
}

fn widgets_alpha(th: &Theme) -> u8 {
    crate::theme::pick(th.dark, 150, 70)
}

fn fuzzy(text: &str, query: &str) -> bool {
    if text.contains(query) {
        return true;
    }

    let mut chars = text.chars();
    query.chars().filter(|c| !c.is_whitespace()).all(|q| chars.any(|c| c == q))
}
