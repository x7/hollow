use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Instant, SystemTime};

use egui::{Align2, Rect, Ui, pos2, vec2};
use hollow_core::vault::Meta;
use hollow_core::wallet::{self, Wallet};
use hollow_core::amount;
use zeroize::Zeroizing;

use crate::app::{Action, Ctx, live_mark};
use crate::icons;
use crate::looks::Look;
use crate::picker;
use crate::session::Live;
use crate::theme::{self, BODY, Face, SMALL, TINY, pick};
use unicode_normalization::UnicodeNormalization;
use crate::wallet::WalletPage;
use crate::widgets::{self, Button, Field, Kind};
use crate::wizard::{Outcome, Wizard};

pub const LIST: f32 = 320.0;
const FOOT: f32 = 58.0;
const SEARCH_FROM: usize = 6;

enum View {
    List,
    Wizard(Box<Wizard>),
    Backup { words: Zeroizing<String>, wallet: Option<Wallet>, confirmed: bool },
}

type Created = Result<(Wallet, Option<Zeroizing<String>>), String>;

pub struct Home {
    wallets: Vec<(PathBuf, Meta)>,
    refresh_at: Instant,
    view: View,
    pub selected: Option<PathBuf>,
    find: String,
    password: String,
    pending: Option<Receiver<Created>>,
    look: Option<Look>,
    error: Option<String>,
    pub picking: bool,
    suggest: bool,
    focus: bool,
}

struct Facts {
    meta: Meta,
    path: PathBuf,
    open: Option<Live>,
    height: Option<u64>,
}

impl Home {
    pub fn new(cx: &Ctx) -> Home {
        let mut home = Home {
            wallets: Vec::new(),
            refresh_at: Instant::now(),
            view: View::List,
            selected: None,
            find: String::new(),
            password: String::new(),
            pending: None,
            look: None,
            error: None,
            picking: false,
            suggest: cx.settings.suggest_words,
            focus: true,
        };
        home.reload(cx);

        home
    }

    pub fn reload(&mut self, cx: &Ctx) {
        self.wallets = wallet::list(&cx.home);
        self.wallets.sort_by_key(|(path, _)| std::cmp::Reverse(cx.recent.get(path).and_then(|t| t.opened.or(t.created))));
        let gone = !self.wallets.iter().any(|(path, _)| Some(path) == self.selected.as_ref());
        if gone {
            self.selected = self.wallets.first().map(|(path, _)| path.clone());
        }

        self.refresh_at = Instant::now();
    }

    fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub fn begin(&mut self, restoring: bool) {
        self.error = None;
        self.password.clear();
        self.view = View::Wizard(Box::new(Wizard::new(restoring, self.suggest)));
    }

    #[cfg(feature = "demo")]
    pub fn wizard(&mut self) -> Option<&mut Wizard> {
        match &mut self.view {
            View::Wizard(w) => Some(w),
            _ => None,
        }
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &mut Ctx, rect: Rect) -> Option<Action> {
        if let Some(action) = self.poll(ui, cx) {
            return Some(action);
        }

        match std::mem::replace(&mut self.view, View::List) {
            View::List => self.list_view(ui, cx, rect),
            View::Wizard(w) => {
                self.wizard_view(ui, cx, rect, w);
                None
            }
            View::Backup { words, wallet, confirmed } => self.backup(ui, cx, rect, words, wallet, confirmed),
        }
    }

    fn poll(&mut self, ui: &Ui, cx: &mut Ctx) -> Option<Action> {
        let rx = self.pending.as_ref()?;
        let res = rx.try_recv().ok()?;
        self.pending = None;
        let (wallet, words) = match res {
            Ok(pair) => pair,
            Err(msg) => {
                self.error = Some(msg);
                self.focus = true;
                return None;
            }
        };
        self.password.clear();
        let restored = matches!(&self.view, View::Wizard(w) if w.restoring);
        if matches!(self.view, View::Wizard(_)) {
            cx.recent.record(&cx.home, wallet.path(), true);
            cx.looks.set(&cx.home, wallet.path(), self.look.take().unwrap_or_default());
        }

        self.selected = Some(wallet.path().to_path_buf());
        self.reload(cx);
        self.view = View::List;
        if let Some(words) = words.filter(|_| !restored) {
            self.view = View::Backup { words, wallet: Some(wallet), confirmed: false };
            return None;
        }

        let msg = format!("Wallet restored. Looking for payments from block {} onwards.", amount::group(wallet.state.restore_height));
        let mut page = open_page(ui, cx, wallet);
        if restored {
            page.say_for(&msg, 7.0);
        }

        Some(Action::Open(page))
    }

    fn list_view(&mut self, ui: &mut Ui, cx: &mut Ctx, rect: Rect) -> Option<Action> {
        let th = cx.th;
        if self.refresh_at.elapsed().as_secs() >= 2 {
            self.reload(cx);
        }

        let wide = pick(rect.width() < 900.0, 260.0, LIST);
        let side = Rect::from_min_max(rect.min, pos2(rect.left() + wide, rect.bottom()));
        let main = Rect::from_min_max(pos2(side.right(), rect.top()), rect.max);
        ui.painter().rect_filled(side, 0.0, th.nav);
        widgets::vline(ui, side.right() - 1.0, rect.top(), rect.bottom(), th.line);
        if self.wallets.is_empty() {
            self.empty(ui, cx, side, main);
            return None;
        }

        let opened = self.keys(ui, cx) | self.list(ui, cx, side);
        let facts = self.facts(cx)?;
        if opened && facts.open.is_some() {
            return Some(Action::Focus(facts.path));
        }

        self.focus |= opened;

        self.detail(ui, cx, main, facts)
    }

    fn order(&self, cx: &Ctx) -> (Vec<usize>, Vec<usize>) {
        let want = self.find.trim().to_lowercase();
        let hits = (0..self.wallets.len()).filter(|i| self.wallets[*i].1.name.to_lowercase().contains(&want));

        hits.partition(|i| cx.open.contains_key(&self.wallets[*i].0))
    }

    fn keys(&mut self, ui: &Ui, cx: &Ctx) -> bool {
        if self.busy() || self.picking || !ui.is_enabled() {
            return false;
        }

        let (open, locked) = self.order(cx);
        let order = [open, locked].concat();
        let at = order.iter().position(|i| Some(&self.wallets[*i].0) == self.selected.as_ref());
        let typing = ui.ctx().egui_wants_keyboard_input();
        if typing && !self.password.is_empty() {
            return false;
        }

        let (down, up, enter) = ui.input_mut(|i| {
            let none = egui::Modifiers::NONE;

            (i.consume_key(none, egui::Key::ArrowDown), i.consume_key(none, egui::Key::ArrowUp), !typing && i.consume_key(none, egui::Key::Enter))
        });
        if !(down || up) || order.is_empty() {
            return enter;
        }

        let next = match (at, down) {
            (Some(at), true) => (at + 1).min(order.len() - 1),
            (Some(at), false) => at.saturating_sub(1),
            (None, _) => 0,
        };
        self.choose(order[next]);

        false
    }

    fn choose(&mut self, idx: usize) {
        let path = self.wallets[idx].0.clone();
        if self.busy() || self.selected.as_ref() == Some(&path) {
            return;
        }

        self.selected = Some(path);
        self.password.clear();
        self.error = None;
        self.focus = true;
    }

    fn list(&mut self, ui: &mut Ui, cx: &Ctx, rect: Rect) -> bool {
        let th = cx.th;
        let mut top = rect.top() + 4.0;
        if self.wallets.len() >= SEARCH_FROM {
            let field = Rect::from_min_size(rect.min + vec2(12.0, 12.0), vec2(rect.width() - 25.0, 34.0));
            Field::new(&mut self.find).hint("Find a wallet").icon("search").at(ui, &th, field);
            top = field.bottom() + 2.0;
        }

        let foot = rect.bottom() - FOOT;
        let area = Rect::from_min_max(pos2(rect.left(), top), pos2(rect.right() - 1.0, foot));
        let (open, locked) = self.order(cx);
        let mut go = false;
        widgets::pane(ui, area, "wallets", vec2(8.0, 4.0), |ui| {
            for (name, group) in [("Open", &open), ("Locked", &locked)] {
                if group.is_empty() {
                    continue;
                }

                group_head(ui, cx, name, group.len());
                for idx in group {
                    go |= self.wallet_row(ui, cx, *idx);
                }

                ui.add_space(6.0);
            }

            if open.is_empty() && locked.is_empty() {
                ui.add_space(16.0);
                widgets::note(ui, "search", th.dim, "No wallet has that name.", th.soft);
            }
        });

        widgets::hline(ui, rect.left(), rect.right() - 1.0, foot, th.line);
        let half = (rect.width() - 33.0) / 2.0;
        let spot = |n: f32| Rect::from_min_size(pos2(rect.left() + 12.0 + n * (half + 8.0), foot + 11.0), vec2(half, 36.0));
        if Button::new("Create", Kind::Plain).icon("plus").enabled(!self.busy()).at(ui, &th, spot(0.0)).clicked() {
            self.begin(false);
        }

        if Button::new("Restore", Kind::Plain).icon("rotate-ccw").enabled(!self.busy()).at(ui, &th, spot(1.0)).clicked() {
            self.begin(true);
        }

        go
    }

    fn wallet_row(&mut self, ui: &mut Ui, cx: &Ctx, idx: usize) -> bool {
        let th = cx.th;
        let (path, meta) = &self.wallets[idx];
        let on = self.selected.as_ref() == Some(path);
        let full = widgets::row(ui, 50.0);
        let rect = Rect::from_min_max(full.min, pos2(full.right(), full.bottom() - 2.0));
        let resp = widgets::click(ui, rect, ("wallet", path));
        widgets::speak(&resp, egui::Role::Row, true, &format!("{}, {}", meta.name, row_note(cx, path, meta)), Some(on));
        widgets::pickable(ui, &th, rect, on, &resp);
        let look = cx.look(path);
        let y = rect.center().y;
        icons::draw(ui.painter(), pos2(rect.left() + 21.0, y), 18.0, &look.icon, cx.wallet_ink(&look, on));

        let live = cx.open.get(path).map(|o| &o.live);
        let busy = live.is_some_and(|l| *l != Live::Synced);
        let room = rect.width() - 42.0 - pick(busy, 36.0, 12.0);
        let x = rect.left() + 42.0;
        widgets::fit(ui, pos2(x, y - 9.0), Align2::LEFT_CENTER, &meta.name, (BODY, Face::Medium, th.text), room);
        widgets::fit(ui, pos2(x, y + 10.0), Align2::LEFT_CENTER, &row_note(cx, path, meta), (TINY, Face::Regular, th.soft), room);
        if let Some(live) = live {
            live_mark(ui, &th, pos2(rect.right() - 18.0, y), live);
        }

        if resp.clicked() {
            self.choose(idx);
        }

        resp.double_clicked()
    }

    fn facts(&self, cx: &Ctx) -> Option<Facts> {
        let (path, meta) = self.wallets.iter().find(|(path, _)| Some(path) == self.selected.as_ref())?;
        let open = cx.open.get(path);

        Some(Facts { meta: meta.clone(), path: path.clone(), open: open.map(|o| o.live.clone()), height: open.and_then(|o| o.height) })
    }

    fn detail(&mut self, ui: &mut Ui, cx: &mut Ctx, rect: Rect, facts: Facts) -> Option<Action> {
        let th = cx.th;
        let mut action = None;
        let pad = pick(rect.width() < 640.0, 28.0, 56.0);
        widgets::pane(ui, rect, "detail", vec2(pad, 48.0), |ui| {
            widgets::narrow(ui, 600.0, |ui| {
                self.heading(ui, cx, &facts);
                ui.add_space(34.0);
                match facts.open {
                    Some(_) => {
                        if Button::new("Go to wallet", Kind::Main).icon("chevron-right").show(ui, &th, 40.0).clicked() {
                            action = Some(Action::Focus(facts.path.clone()));
                        }
                    }
                    None => self.unlock(ui, cx, &facts.path),
                }

                ui.add_space(42.0);
                about(ui, cx, &facts);
                ui.add_space(22.0);
                if Button::new("Show in folder", Kind::Plain).icon("folder-open").show(ui, &th, 36.0).clicked() {
                    show_in_folder(facts.path.clone());
                }
            });
        });
        if self.picking {
            self.picking = picker::dialog(ui, cx, &facts.path, &facts.meta.name);
        }

        action
    }

    fn heading(&mut self, ui: &mut Ui, cx: &Ctx, facts: &Facts) {
        let th = cx.th;
        let rect = widgets::row(ui, 40.0);
        let look = cx.look(&facts.path);
        let spot = Rect::from_center_size(pos2(rect.left() + 13.0, rect.center().y), vec2(38.0, 38.0));
        let resp = widgets::click(ui, spot, "change-icon").on_hover_text("Change icon");
        widgets::speak(&resp, egui::Role::Button, true, "Change icon", None);
        if resp.hovered() {
            ui.painter().rect_filled(spot, widgets::RADIUS, th.pick);
        }

        let own = pick(cx.settings.accents, look.tint(th.dark), None);
        icons::draw(ui.painter(), spot.center(), 26.0, &look.icon, own.unwrap_or(th.text));
        if resp.clicked() {
            self.picking = true;
        }

        let at = pos2(rect.left() + 42.0, rect.center().y);
        widgets::fit(ui, at, Align2::LEFT_CENTER, &facts.meta.name, (24.0, Face::Bold, th.text), rect.width() - 42.0);
        widgets::line(ui, 24.0, &subtitle(cx, facts), (BODY, Face::Regular, th.soft));
    }

    fn unlock(&mut self, ui: &mut Ui, cx: &Ctx, path: &Path) {
        let th = cx.th;
        let busy = self.busy();
        widgets::label(ui, &th, "Password");
        let rect = widgets::row(ui, 40.0);
        let wide = (rect.width() - 132.0).min(400.0);
        let spot = Rect::from_min_size(rect.min, vec2(wide, 40.0));
        let resp = ui.add_enabled_ui(!busy, |ui| Field::new(&mut self.password).password().error(self.error.is_some()).at(ui, &th, spot)).inner;
        if std::mem::take(&mut self.focus) {
            resp.request_focus();
        }

        let ready = !busy && !self.password.is_empty();
        let go = Rect::from_min_size(pos2(spot.right() + 12.0, rect.top()), vec2(120.0, 40.0));
        let label = pick(busy, "Unlocking", "Unlock");
        let mut button = Button::new(label, Kind::Main).enabled(ready);
        if !busy {
            button = button.icon("lock-open");
        }

        let hit = button.at(ui, &th, go).clicked();
        if (hit || widgets::entered(ui, &resp)) && ready {
            self.start_open(cx, path.to_path_buf());
        }

        if let Some(err) = &self.error {
            ui.add_space(8.0);
            widgets::note(ui, "triangle-alert", th.bad, err, th.bad);
        }
    }

    fn start_open(&mut self, cx: &Ctx, path: PathBuf) {
        let (tx, rx) = channel();
        let password = Zeroizing::new(self.password.clone());
        self.error = None;
        cx.rt.spawn_blocking(move || {
            let res = Wallet::open(&path, &password).map(|w| (w, None)).map_err(|e| e.to_string());
            let _ = tx.send(res);
        });
        self.pending = Some(rx);
    }

    fn empty(&mut self, ui: &mut Ui, cx: &Ctx, side: Rect, main: Rect) {
        let th = cx.th;
        widgets::left(ui, side.left() + 20.0, side.top() + 24.0, "Wallets", (TINY, Face::Medium, th.dim));
        widgets::left(ui, side.left() + 20.0, side.top() + 52.0, "None on this computer yet", (SMALL, Face::Regular, th.soft));

        let y = side.bottom() - 20.0;
        widgets::dot(ui, pos2(side.left() + 22.0, y), th.dim);
        widgets::left(ui, side.left() + 34.0, y, "Connects when a wallet is open", (TINY, Face::Regular, th.soft));
        let pad = pick(main.width() < 640.0, 28.0, 56.0);
        widgets::pane(ui, main, "welcome", vec2(pad, 56.0), |ui| widgets::narrow(ui, 600.0, |ui| self.welcome(ui, cx)));
    }

    fn welcome(&mut self, ui: &mut Ui, cx: &Ctx) {
        let th = cx.th;
        let mark = widgets::row(ui, 64.0);
        icons::logo(ui.painter(), &th, mark.min + vec2(24.0, 32.0), 64.0);
        ui.add_space(24.0);
        widgets::line(ui, 34.0, "Start with a wallet", (24.0, Face::Bold, th.text));
        ui.add_space(4.0);
        let pitch = "A wallet is one encrypted file on this computer. Hollow has no account to sign up for and keeps no copy of your keys.";
        widgets::narrow(ui, 520.0, |ui| {
            widgets::para(ui, pitch, BODY, th.soft);
        });
        ui.add_space(24.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            if Button::new("Create wallet", Kind::Main).show(ui, &th, 40.0).clicked() {
                self.begin(false);
            }

            if Button::new("Restore wallet", Kind::Plain).show(ui, &th, 40.0).clicked() {
                self.begin(true);
            }
        });
        ui.add_space(50.0);
        let folder = wallet::wallet_dir(&cx.home);
        let shown = folder.display().to_string();
        detail_row(ui, cx, "Wallet folder", &shown, Face::Mono);
        detail_row(ui, cx, "Encryption", "Argon2id and XChaCha20-Poly1305", Face::Regular);
        detail_row(ui, cx, "Restores from", "16 words, 25 words, or private keys", Face::Regular);
        widgets::rule(ui, &th);
        ui.add_space(22.0);
        if Button::new("Open wallet folder", Kind::Plain).icon("folder-open").show(ui, &th, 36.0).clicked() {
            let _ = std::process::Command::new(OPENER).arg(folder).spawn();
        }
    }

    fn wizard_view(&mut self, ui: &mut Ui, cx: &mut Ctx, rect: Rect, mut wizard: Box<Wizard>) {
        let taken: Vec<PathBuf> = self.wallets.iter().map(|(path, _)| path.clone()).collect();
        let outcome = wizard.show(ui, cx, rect, &taken, self.busy(), &mut self.error);
        if wizard.suggest != cx.settings.suggest_words {
            self.suggest = wizard.suggest;
            cx.settings.suggest_words = wizard.suggest;
            cx.settings.save(&cx.home);
        }

        match outcome {
            Outcome::Stay => self.view = View::Wizard(wizard),
            Outcome::Leave => self.error = None,
            Outcome::Create(order) => {
                self.look = Some(order.look.clone());
                self.error = None;
                let (tx, rx) = channel();
                let home = cx.home.clone();
                cx.rt.spawn_blocking(move || {
                    let res = Wallet::create(&home, &order.name, &order.password, order.network, order.restore, order.height).map_err(|e| e.to_string());
                    let _ = tx.send(res);
                });
                self.pending = Some(rx);
                self.view = View::Wizard(wizard);
            }
        }
    }

    fn backup(&mut self, ui: &mut Ui, cx: &mut Ctx, rect: Rect, words: Zeroizing<String>, mut wallet: Option<Wallet>, mut confirmed: bool) -> Option<Action> {
        let th = cx.th;
        let mut go = false;
        let (main, _) = crate::wizard::guide(ui, cx, rect, &crate::wizard::FRESH, 2, false);
        widgets::pane(ui, main, "backup", vec2(crate::wizard::pad(main), 40.0), |ui| {
            widgets::narrow(ui, 712.0, |ui| {
                widgets::line(ui, 32.0, "Write down your recovery phrase", (24.0, Face::Bold, th.text));
                ui.add_space(4.0);
                let count = words.split_whitespace().count();
                widgets::para(ui, &format!("Put these {count} words on paper, in order. Anyone who has them can spend your money."), BODY, th.soft);
                ui.add_space(22.0);
                word_grid(ui, cx, &words);
                ui.add_space(22.0);
                widgets::check(ui, &th, &mut confirmed, "I've written the words down and stored them safely.");
                ui.add_space(18.0);
                go = Button::new("Open wallet", Kind::Main).enabled(confirmed).show(ui, &th, 40.0).clicked();
            });
        });
        if go && let Some(wallet) = wallet.take() {
            return Some(Action::Open(open_page(ui, cx, wallet)));
        }

        self.view = View::Backup { words, wallet, confirmed };

        None
    }
}

fn group_head(ui: &mut Ui, cx: &Ctx, name: &str, count: usize) {
    let rect = widgets::row(ui, 30.0);
    let y = rect.center().y;
    widgets::left(ui, rect.left() + 12.0, y, name, (TINY, Face::Medium, cx.th.dim));
    widgets::right(ui, rect.right() - 12.0, y, &count.to_string(), (TINY, Face::Mono, cx.th.dim));
}

pub fn live_text(live: &Live) -> String {
    match live {
        Live::Synced => "Synchronized".into(),
        Live::Syncing(part) => format!("Syncing, {}%", (part * 100.0).min(99.0) as u32),
        Live::Connecting => "Connecting".into(),
        Live::Trouble(what, _) => what.to_string(),
        Live::Locked(Some(1)) => "Locked after 1 minute".into(),
        Live::Locked(Some(minutes)) => format!("Locked after {minutes} minutes"),
        Live::Locked(None) => "Locked".into(),
    }
}

fn row_note(cx: &Ctx, path: &Path, meta: &Meta) -> String {
    if let Some(open) = cx.open.get(path) {
        return live_text(&open.live);
    }

    let when = cx.recent.get(path).and_then(|t| t.opened).map(|t| format!("opened {}", ago(t))).unwrap_or_else(|| "not opened yet".into());
    let parts = [pick(meta.network == "mainnet", String::new(), capital(&meta.network)), pick(meta.view_only, "view only".into(), String::new()), when];

    capital(&parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(", "))
}

fn subtitle(cx: &Ctx, facts: &Facts) -> String {
    match &facts.open {
        Some(Live::Locked(_)) => "Open in a tab, locked.".into(),
        Some(live) => format!("Open in a tab. {}.", live_text(live)),
        None => match cx.recent.get(&facts.path).and_then(|t| t.opened) {
            Some(time) => format!("Locked. Last opened {}.", ago(time)),
            None => "Locked. Not opened yet.".into(),
        },
    }
}

pub fn detail_row(ui: &mut Ui, cx: &Ctx, name: &str, value: &str, face: Face) {
    let th = cx.th;
    widgets::rule(ui, &th);
    let rect = widgets::row(ui, 37.0);
    let y = rect.center().y;
    let gutter = pick(rect.width() < 480.0, 150.0, 200.0);
    let size = pick(face == Face::Mono, SMALL, BODY);
    widgets::left(ui, rect.left(), y, name, (BODY, Face::Regular, th.soft));
    let room = rect.width() - gutter;
    let text = match face {
        Face::Mono => widgets::path_text(ui, value, size, face, room),
        _ => value.to_string(),
    };
    let shown = widgets::fit(ui, pos2(rect.left() + gutter, y), Align2::LEFT_CENTER, &text, (size, face, th.text), room);
    widgets::full_tip(ui, shown, value, &text);
}

fn about(ui: &mut Ui, cx: &Ctx, facts: &Facts) {
    let th = cx.th;
    let stat = std::fs::metadata(&facts.path).ok();
    let made = cx.recent.get(&facts.path).and_then(|t| t.created);
    let birth = stat.as_ref().and_then(|m| m.created().ok());
    let date = made.or(birth).map(|t| local(t, "%-d %b %Y")).unwrap_or_else(|| "Unavailable".into());
    let size = stat.map(|m| format!("{} bytes", amount::group(m.len()))).unwrap_or_else(|| "Unavailable".into());
    let file = facts.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let height = facts.height.map(amount::group).unwrap_or_else(|| "Unlock to see".into());
    let what = pick(facts.meta.view_only, "View only, it can't send", "Full wallet, it can send and receive");

    widgets::line(ui, 34.0, "About this wallet", (BODY, Face::Medium, th.text));
    detail_row(ui, cx, "Network", &capital(&facts.meta.network), Face::Regular);
    detail_row(ui, cx, "Type", what, Face::Regular);
    detail_row(ui, cx, pick(made.is_some(), "Created", "File created"), &date, Face::Regular);
    detail_row(ui, cx, "File", &file, Face::Mono);
    detail_row(ui, cx, "File size", &size, Face::Regular);
    detail_row(ui, cx, "Restore height", &height, Face::Regular);
    if !matches!(facts.open, Some(Live::Synced | Live::Syncing(_) | Live::Connecting | Live::Trouble(..))) {
        detail_row(ui, cx, "Balance and history", "Unlock to see", Face::Regular);
    }

    widgets::rule(ui, &th);
}

pub fn capital(s: &str) -> String {
    let mut chars = s.chars();

    chars.next().map(|first| first.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default()
}

fn local(t: SystemTime, format: &str) -> String {
    chrono::DateTime::<chrono::Local>::from(t).format(format).to_string()
}

fn ago(when: SystemTime) -> String {
    let secs = SystemTime::now().duration_since(when).map(|d| d.as_secs()).unwrap_or(0);
    match secs {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", secs / 60),
        3600..86400 => format!("{} h ago", secs / 3600),
        86400..172800 => "yesterday".into(),
        172800..15552000 => local(when, "%-d %b"),
        _ => local(when, "%-d %b %Y"),
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn show_in_folder(path: PathBuf) {
    std::thread::spawn(move || {
        let mut uri = String::from("file://");
        for &b in path.as_os_str().as_encoded_bytes() {
            let plain = b.is_ascii_alphanumeric() || b"/-._~".contains(&b);
            uri.push_str(&pick(plain, (b as char).to_string(), format!("%{b:02X}")));
        }

        let ok = std::process::Command::new("gdbus")
            .args([
                "call",
                "--session",
                "--dest",
                "org.freedesktop.FileManager1",
                "--object-path",
                "/org/freedesktop/FileManager1",
                "--method",
                "org.freedesktop.FileManager1.ShowItems",
                &format!("['{uri}']"),
                "",
            ])
            .output()
            .is_ok_and(|o| o.status.success());
        if !ok && let Some(dir) = path.parent() {
            let _ = std::process::Command::new(OPENER).arg(dir).status();
        }
    });
}

#[cfg(target_os = "macos")]
fn show_in_folder(path: PathBuf) {
    let _ = std::process::Command::new("open").arg("-R").arg(path).spawn();
}

#[cfg(windows)]
fn show_in_folder(path: PathBuf) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new(OPENER).raw_arg(format!("/select,\"{}\"", path.display())).spawn();
}

#[cfg(all(unix, not(target_os = "macos")))]
const OPENER: &str = "xdg-open";
#[cfg(target_os = "macos")]
const OPENER: &str = "open";
#[cfg(windows)]
const OPENER: &str = "explorer";

fn open_page(ui: &Ui, cx: &mut Ctx, wallet: Wallet) -> Box<WalletPage> {
    cx.recent.record(&cx.home, wallet.path(), false);

    Box::new(WalletPage::new(ui.ctx(), cx, wallet))
}

pub fn word_grid(ui: &mut Ui, cx: &Ctx, words: &str) {
    let th = cx.th;
    let composed: String = words.nfc().collect();
    let list: Vec<&str> = composed.split_whitespace().collect();
    let face = theme::phrase_font(BODY, &composed);
    let cell = vec2(((ui.available_width() + 10.0) / 4.0).floor(), 48.0);
    let rect = widgets::row(ui, cell.y * list.len().div_ceil(4) as f32 - 10.0);
    for (idx, word) in list.iter().enumerate() {
        let min = rect.min + vec2((idx % 4) as f32 * cell.x, (idx / 4) as f32 * cell.y);
        let spot = Rect::from_min_size(min, cell - vec2(10.0, 10.0));
        ui.painter().rect_filled(spot, widgets::RADIUS, th.raised);
        widgets::right(ui, spot.left() + 28.0, spot.center().y, &(idx + 1).to_string(), (TINY, Face::Mono, th.dim));
        let galley = ui.painter().layout_no_wrap(word.to_string(), face.clone(), th.text);
        ui.painter().galley(pos2(spot.left() + 40.0, spot.center().y - galley.size().y / 2.0), galley, th.text);
    }
}
