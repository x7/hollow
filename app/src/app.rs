use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::viewport::{ResizeDirection, ViewportCommand};
use egui::{Align2, Color32, CornerRadius, CursorIcon, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use tokio::runtime::Handle;

use crate::home::Home;
use crate::icons;
use crate::looks::{Look, Looks};
use crate::network::Network;
use crate::prefs::Prefs;
use crate::recent::Recent;
use crate::session::Live;
use crate::settings::Settings;
use crate::theme::{Face, SMALL, Theme, pick};
use crate::wallet::WalletPage;
use crate::widgets;

pub const TOP: f32 = 42.0;
pub const OWN_FRAME: bool = !cfg!(target_os = "macos");
const GRIP: f32 = 5.0;
const NAME_MAX: f32 = 170.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Active {
    Home,
    Settings,
    Wallet(u64),
}

pub struct Tab {
    pub id: u64,
    pub page: Box<WalletPage>,
}

pub struct Open {
    pub live: Live,
    pub height: Option<u64>,
}

pub struct Ctx {
    pub th: Theme,
    pub rt: Handle,
    pub home: PathBuf,
    pub settings: Settings,
    pub open: HashMap<PathBuf, Open>,
    pub recent: Recent,
    pub looks: Looks,
    pub net: Network,
    pub peek: bool,
}

impl Ctx {
    pub fn hidden(&self) -> bool {
        self.settings.hide_balance && !self.peek
    }

    pub fn wallet_ink(&self, look: &Look, on: bool) -> Color32 {
        let own = pick(self.settings.accents, look.tint(self.th.dark), None);

        own.unwrap_or(pick(on, self.th.accent, self.th.soft))
    }

    pub fn look(&self, path: &Path) -> Look {
        self.looks.get(path)
    }
}

pub enum Action {
    Open(Box<WalletPage>),
    Focus(PathBuf),
    Close,
    Settings(usize),
    SettingsChanged,
}

pub struct App {
    pub cx: Ctx,
    pub tabs: Vec<Tab>,
    pub active: Active,
    pub home: Home,
    pub prefs: Prefs,
    next_id: u64,
    last_input: Instant,
    applied: Settings,
}

enum Strip {
    Go(Active),
    Close(u64),
    Move(usize, usize),
}

impl App {
    pub fn new(cc: &eframe::CreationContext, rt: Handle, home: PathBuf) -> App {
        crate::theme::install_fonts(&cc.egui_ctx);
        let settings = Settings::load(&home);
        let th = Theme::resolve(&settings.theme, cc.egui_ctx.system_theme());
        th.apply(&cc.egui_ctx);
        let cx = Ctx {
            th,
            rt,
            home: home.clone(),
            settings: settings.clone(),
            open: Default::default(),
            recent: Recent::load(&home),
            looks: Looks::load(&home),
            net: Default::default(),
            peek: false,
        };

        App {
            home: Home::new(&cx),
            prefs: Prefs::new(&settings),
            cx,
            tabs: Vec::new(),
            active: Active::Home,
            next_id: 1,
            last_input: Instant::now(),
            applied: settings,
        }
    }

    fn sync_theme(&mut self, ctx: &egui::Context) {
        let want = Theme::resolve(&self.cx.settings.theme, ctx.system_theme());
        if want.dark == self.cx.th.dark {
            return;
        }

        self.cx.th = want;
        want.apply(ctx);
        ctx.request_repaint();
    }

    pub fn add_tab(&mut self, page: Box<WalletPage>) {
        let id = self.next_id;
        self.next_id += 1;
        self.tabs.push(Tab { id, page });
        self.active = Active::Wallet(id);
    }

    fn slot(&self, id: u64) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    fn close_tab(&mut self, id: u64) {
        let Some(idx) = self.slot(id) else { return };
        self.tabs.remove(idx);
        if self.active != Active::Wallet(id) {
            return;
        }

        let next = self.tabs.get(idx).or(self.tabs.last());
        self.active = next.map(|t| Active::Wallet(t.id)).unwrap_or(Active::Home);
    }

    fn close_active(&mut self) {
        match self.active {
            Active::Wallet(id) => self.close_tab(id),
            _ => self.active = Active::Home,
        }
    }

    fn cycle(&mut self) {
        let mut order = vec![Active::Home];
        order.extend(self.tabs.iter().map(|t| Active::Wallet(t.id)));
        let at = order.iter().position(|a| *a == self.active).unwrap_or(0);
        self.active = order[(at + 1) % order.len()];
    }

    pub fn refresh_open(&mut self) {
        self.cx.open = self.tabs.iter().map(|t| (t.page.path.clone(), Open { live: t.page.live(), height: t.page.restore_height() })).collect();
    }

    fn autolock(&mut self, ui: &Ui) {
        let active = ui.input(|i| !i.events.is_empty() || i.pointer.is_moving());
        if active {
            self.last_input = Instant::now();
        }

        let minutes = self.cx.settings.autolock_minutes;
        if minutes == 0 || self.last_input.elapsed() < Duration::from_secs(minutes as u64 * 60) {
            return;
        }

        self.lock_all(Some(minutes));
    }

    fn lock_all(&mut self, idle: Option<u32>) {
        for tab in self.tabs.iter_mut() {
            tab.page.lock(idle);
        }
    }

    fn peek(&mut self, ctx: &egui::Context) {
        let free = ctx.memory(|m| m.focused()).is_none();
        let held = ctx.input(|i| i.focused && i.modifiers.is_none() && i.key_down(egui::Key::Space));
        self.cx.peek = free && held && self.cx.settings.hide_balance;
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let [new, close, hide, lock, next] = ctx.input_mut(|i| {
            let keys = [egui::Key::T, egui::Key::W, egui::Key::H, egui::Key::L].map(|k| i.consume_key(egui::Modifiers::COMMAND, k));
            let next = i.consume_key(egui::Modifiers::CTRL, egui::Key::Tab);

            [keys[0], keys[1], keys[2], keys[3], next]
        });
        if lock {
            self.lock_all(None);
        }

        if hide {
            self.cx.settings.hide_balance = !self.cx.settings.hide_balance;
            self.apply_settings();
        }

        if new {
            self.active = Active::Home;
        }

        if close {
            self.close_active();
        }

        if next {
            self.cycle();
        }
    }

    fn run_action(&mut self, action: Action) {
        match action {
            Action::Open(page) => self.add_tab(page),
            Action::Focus(path) => {
                if let Some(tab) = self.tabs.iter().find(|t| t.page.path == path) {
                    self.active = Active::Wallet(tab.id);
                }
            }
            Action::Close => self.close_active(),
            Action::Settings(section) => {
                self.prefs.section = section;
                self.active = Active::Settings;
            }
            Action::SettingsChanged => self.apply_settings(),
        }
    }

    fn apply_settings(&mut self) {
        self.cx.settings.save(&self.cx.home);
        let proxy = self.cx.settings.proxy();
        let old = std::mem::replace(&mut self.applied, self.cx.settings.clone());
        for tab in self.tabs.iter_mut() {
            let url = self.cx.settings.node(&tab.page.network);
            if url != old.node(&tab.page.network) || proxy != old.proxy() {
                tab.page.set_node(&url, proxy.clone());
            }
        }
    }

    fn strip(&mut self, ui: &mut Ui, rect: Rect) -> Option<Strip> {
        let th = self.cx.th;
        ui.painter().rect_filled(rect, 0.0, th.strip);
        self.drag_area(ui, rect);
        let mut action = None;

        let home = Rect::from_min_max(pos2(rect.left() + 8.0, rect.top() + 6.0), pos2(rect.left() + 52.0, rect.bottom()));
        if tab_shape(ui, &th, home, self.active == Active::Home, "home").on_hover_text("Wallets (Ctrl+T)").clicked() {
            action = Some(Strip::Go(Active::Home));
        }

        icons::logo(ui.painter(), &th, home.center(), 16.0);
        let end = self.window_buttons(ui, rect);
        if widgets::icon_button(ui, &th, pos2(end - 20.0, rect.center().y), 16.0, "settings-2", "Settings").clicked() {
            action = Some(Strip::Go(pick(self.active == Active::Settings, Active::Home, Active::Settings)));
        }

        if self.active == Active::Settings {
            widgets::hline(ui, end - 28.0, end - 12.0, rect.bottom() - 8.0, th.solid);
        }

        let room = Rect::from_min_max(pos2(home.right() + 4.0, rect.top()), pos2(end - 76.0, rect.bottom()));
        let mut used = room.left();
        ui.scope_builder(egui::UiBuilder::new().max_rect(room), |ui| {
            let hidden = egui::scroll_area::ScrollBarVisibility::AlwaysHidden;
            egui::ScrollArea::horizontal().scroll_bar_visibility(hidden).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for idx in 0..self.tabs.len() {
                        let (hit, right) = self.tab(ui, idx);
                        action = hit.or(action.take());
                        used = right;
                    }
                });
            });
        });
        let plus = pos2(used.min(room.right()) + 22.0, rect.center().y + 3.0);
        if !self.tabs.is_empty() && widgets::icon_button(ui, &th, plus, 16.0, "plus", "Open another wallet").clicked() {
            action = Some(Strip::Go(Active::Home));
        }

        action
    }

    fn tab(&self, ui: &mut Ui, idx: usize) -> (Option<Strip>, f32) {
        let th = self.cx.th;
        let Tab { id, page } = &self.tabs[idx];
        let on = self.active == Active::Wallet(*id);
        let live = page.live();
        let name = widgets::width(ui, &page.name, SMALL, Face::Medium).min(NAME_MAX);
        let tail = pick(on || live != Live::Synced, 46.0, 28.0);
        let (full, _) = ui.allocate_exact_size(vec2((name + tail + 30.0).round(), TOP), Sense::hover());
        let rect = Rect::from_min_max(pos2(full.left(), full.top() + 6.0), full.max);
        let resp = tab_shape(ui, &th, rect, on, ("tab", id));

        let y = rect.center().y;
        let look = self.cx.look(&page.path);
        let ink = pick(on || resp.hovered(), th.text, th.soft);
        icons::draw(ui.painter(), pos2(rect.left() + 20.0, y), 16.0, &look.icon, self.cx.wallet_ink(&look, on));
        widgets::fit(ui, pos2(rect.left() + 36.0, y), Align2::LEFT_CENTER, &page.name, (SMALL, Face::Medium, ink), NAME_MAX);

        let end = pos2(rect.right() - 16.0, y);
        let close = Rect::from_center_size(end, vec2(22.0, 22.0));
        let over = ui.rect_contains_pointer(close);
        if on || over {
            let hit = widgets::hand(ui.interact(close, ui.scope_id().with(("close", id)), Sense::click()), true).on_hover_text("Close tab (Ctrl+W)");
            if hit.hovered() {
                ui.painter().rect_filled(close, 4.0, pick(on, th.pick, th.raised));
            }

            icons::draw(ui.painter(), end, 14.0, "x", pick(hit.hovered(), th.text, th.soft));
            if hit.clicked() {
                return (Some(Strip::Close(*id)), full.right());
            }
        }

        if !on && !over {
            live_mark(ui, &th, end, &live);
        }

        let next_on = self.tabs.get(idx + 1).is_none_or(|t| self.active == Active::Wallet(t.id));
        if !on && !next_on {
            widgets::vline(ui, rect.right() + 1.0, y - 7.0, y + 7.0, th.rim);
        }

        let seen = ui.scope_id().with("seen-tab");
        if on && ui.data(|d| d.get_temp::<u64>(seen)) != Some(*id) {
            ui.scroll_to_rect(full, None);
            ui.data_mut(|d| d.insert_temp(seen, *id));
        }

        (self.tab_hit(&resp, idx, full), full.right())
    }

    fn tab_hit(&self, resp: &egui::Response, idx: usize, rect: Rect) -> Option<Strip> {
        let id = self.tabs[idx].id;
        if resp.middle_clicked() {
            return Some(Strip::Close(id));
        }

        if resp.clicked() {
            return Some(Strip::Go(Active::Wallet(id)));
        }

        let pos = resp.interact_pointer_pos().filter(|_| resp.dragged())?;
        let shift = ((pos.x - rect.center().x) / rect.width()).round() as isize;
        let target = idx.saturating_add_signed(shift).min(self.tabs.len() - 1);

        (target != idx).then_some(Strip::Move(idx, target))
    }

    fn drag_area(&self, ui: &Ui, rect: Rect) {
        if !OWN_FRAME {
            return;
        }

        let resp = ui.interact(rect, ui.scope_id().with("drag"), Sense::CLICK | Sense::DRAG);
        if resp.double_clicked() {
            toggle_maximized(ui);
            return;
        }

        if resp.drag_started_by(egui::PointerButton::Primary) {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
    }

    fn window_buttons(&self, ui: &Ui, rect: Rect) -> f32 {
        if !OWN_FRAME {
            return rect.right() - 8.0;
        }

        let th = self.cx.th;
        let y = rect.center().y;
        let spot = |back: f32| pos2(rect.right() - back, y);
        if widgets::icon_hit(ui, &th, spot(22.0), 15.0, "x", "Close", Sense::CLICK).clicked() {
            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
        }

        if widgets::icon_hit(ui, &th, spot(52.0), 12.0, "square", "Maximize", Sense::CLICK).clicked() {
            toggle_maximized(ui);
        }

        if widgets::icon_hit(ui, &th, spot(82.0), 14.0, "minus", "Minimize", Sense::CLICK).clicked() {
            ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true));
        }

        let edge = rect.right() - 108.0;
        widgets::vline(ui, edge, y - 7.0, y + 7.0, th.rim);

        edge - 4.0
    }

    fn body(&mut self, ui: &mut Ui, rect: Rect) -> Option<Action> {
        let cx = &mut self.cx;
        let id = match self.active {
            Active::Home => return self.home.show(ui, cx, rect),
            Active::Settings => return self.prefs.show(ui, cx, rect),
            Active::Wallet(id) => id,
        };
        let tab = self.tabs.iter_mut().find(|t| t.id == id)?;

        ui.push_id(id, |ui| tab.page.show(ui, cx, rect)).inner
    }

    pub fn frame(&mut self, ui: &mut Ui) {
        let full = ui.max_rect();
        let strip = Rect::from_min_max(full.min, pos2(full.right(), full.top() + TOP));
        ui.painter().rect_filled(full, 0.0, self.cx.th.bg);
        match self.strip(ui, strip) {
            Some(Strip::Go(active)) => self.active = active,
            Some(Strip::Close(id)) => self.close_tab(id),
            Some(Strip::Move(from, to)) => {
                let tab = self.tabs.remove(from);
                self.active = Active::Wallet(tab.id);
                self.tabs.insert(to, tab);
            }
            None => {}
        }

        self.refresh_open();
        let rest = Rect::from_min_max(pos2(full.left(), strip.bottom()), full.max);
        if let Some(action) = self.body(ui, rest) {
            self.run_action(action);
        }

        window_edge(ui, &self.cx.th, full);
    }
}

fn tab_shape(ui: &Ui, th: &Theme, rect: Rect, on: bool, salt: impl std::hash::Hash + std::fmt::Debug) -> egui::Response {
    let resp = widgets::hand(ui.interact(rect, ui.scope_id().with(salt), Sense::click_and_drag()), true);
    let round = CornerRadius { nw: 6, ne: 6, sw: 0, se: 0 };
    if on {
        ui.painter().rect_filled(rect, round, th.nav);
    }

    if !on && resp.hovered() {
        ui.painter().rect_filled(rect, round, th.nav.gamma_multiply(0.6));
    }

    widgets::focus_ring(ui, rect.shrink(2.0), &resp);

    resp
}

pub fn live_mark(ui: &Ui, th: &Theme, at: egui::Pos2, live: &Live) {
    match live {
        Live::Synced => {}
        Live::Syncing(_) | Live::Connecting => widgets::spinner(ui, th, at, 5.0),
        Live::Locked(_) => icons::draw(ui.painter(), at, 13.0, "lock", th.dim),
        Live::Trouble(..) => widgets::dot(ui, at, th.bad),
    }
}

fn toggle_maximized(ui: &Ui) {
    let now = ui.input(|i| i.viewport().maximized.unwrap_or(false));
    ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!now));
}

fn window_edge(ui: &Ui, th: &Theme, rect: Rect) {
    let filled = ui.input(|i| i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false));
    if !OWN_FRAME || filled {
        return;
    }

    ui.painter().rect_stroke(rect, 0.0, Stroke::new(1.0, th.rim), StrokeKind::Inside);
    let Some(pos) = ui.input(|i| i.pointer.hover_pos()) else { return };
    let near = [pos.y < rect.top() + GRIP, pos.y > rect.bottom() - GRIP, pos.x < rect.left() + GRIP, pos.x > rect.right() - GRIP];
    let (way, cursor) = match near {
        [true, _, true, _] => (ResizeDirection::NorthWest, CursorIcon::ResizeNorthWest),
        [true, _, _, true] => (ResizeDirection::NorthEast, CursorIcon::ResizeNorthEast),
        [_, true, true, _] => (ResizeDirection::SouthWest, CursorIcon::ResizeSouthWest),
        [_, true, _, true] => (ResizeDirection::SouthEast, CursorIcon::ResizeSouthEast),
        [true, ..] => (ResizeDirection::North, CursorIcon::ResizeNorth),
        [_, true, ..] => (ResizeDirection::South, CursorIcon::ResizeSouth),
        [_, _, true, _] => (ResizeDirection::West, CursorIcon::ResizeWest),
        [_, _, _, true] => (ResizeDirection::East, CursorIcon::ResizeEast),
        _ => return,
    };
    ui.ctx().set_cursor_icon(cursor);
    if ui.input(|i| i.pointer.primary_pressed()) {
        ui.ctx().send_viewport_cmd(ViewportCommand::BeginResize(way));
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.sync_theme(&ctx);
        fit_zoom(&ctx);
        self.autolock(ui);
        self.shortcuts(&ctx);
        self.peek(&ctx);
        egui::CentralPanel::no_frame().show(ui, |ui| self.frame(ui));
        self.sync_theme(&ctx);
        ctx.request_repaint_after(Duration::from_secs(1));
    }
}

pub const LEAST: [f32; 2] = [680.0, 440.0];

fn fit_zoom(ctx: &egui::Context) {
    let zoom = ctx.zoom_factor();
    if let Some(fitted) = zoom_that_fits(zoom, ctx.content_rect().size()) {
        ctx.set_zoom_factor(fitted);
    }
}

fn zoom_that_fits(zoom: f32, size: egui::Vec2) -> Option<f32> {
    let room = (size.x / LEAST[0]).min(size.y / LEAST[1]);
    if zoom <= 1.0 || room >= 0.999 {
        return None;
    }

    Some((zoom * room).max(1.0))
}

#[cfg(test)]
mod zoom_tests {
    use super::*;

    #[test]
    fn zoom_stops_where_the_layout_still_fits() {
        assert_eq!(zoom_that_fits(1.5, egui::vec2(680.0, 440.0) / 1.5), Some(1.0));
        assert_eq!(zoom_that_fits(1.5, egui::vec2(1280.0, 800.0) / 1.5), None);
        let fitted = zoom_that_fits(1.5, egui::vec2(900.0, 600.0) / 1.5).unwrap();
        assert!((fitted - 900.0 / 680.0).abs() < 0.01);
        assert_eq!(zoom_that_fits(1.0, egui::vec2(500.0, 300.0)), None);
    }
}
