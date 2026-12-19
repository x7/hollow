use std::path::PathBuf;

use egui::{Rect, Ui, pos2, vec2};
use hollow_core::wallet::{self, Restore};
use hollow_core::{Network, keys};
use unicode_normalization::UnicodeNormalization;
use zeroize::{Zeroize, Zeroizing};

use crate::app::Ctx;
use crate::home::LIST;
use crate::icons;
use crate::looks::Look;
use crate::picker;
use crate::theme::{BODY, Face, MONO, SMALL, TINY, pick};
use crate::widgets::{self, Button, Field, Kind};
use crate::words;

const MIN_PASSWORD: usize = 8;
pub const FRESH: [&str; 3] = ["Name and network", "Password", "Recovery phrase"];
const RESTORED: [&str; 3] = ["Recovery phrase or keys", "Name and network", "Password"];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Fresh,
    Short,
    Long,
    Keys,
}

impl Method {
    fn words(self) -> usize {
        match self {
            Method::Short => 16,
            Method::Long => 25,
            Method::Fresh | Method::Keys => 0,
        }
    }
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Step {
    Source,
    Name,
    Password,
}

#[derive(Default)]
pub struct Form {
    pub name: String,
    network: Option<Network>,
    pub password: Zeroizing<String>,
    pub confirm: Zeroizing<String>,
    pub words: Vec<Zeroizing<String>>,
    address: String,
    view_key: Zeroizing<String>,
    spend_key: Zeroizing<String>,
    height: String,
    pub look: Look,
}

pub struct Wizard {
    pub form: Form,
    step: Step,
    method: Method,
    pub restoring: bool,
    show_words: bool,
    pub suggest: bool,
    mark: usize,
    listing: bool,
    focus: bool,
}

pub struct Order {
    pub name: String,
    pub password: Zeroizing<String>,
    pub network: Network,
    pub restore: Restore,
    pub height: Option<u64>,
    pub look: Look,
}

pub enum Outcome {
    Stay,
    Leave,
    Create(Order),
}

pub fn pad(main: Rect) -> f32 {
    pick(main.width() < 640.0, 28.0, 56.0)
}

pub fn guide(ui: &mut Ui, cx: &Ctx, rect: Rect, steps: &[&str; 3], on: usize, back: bool) -> (Rect, bool) {
    let th = cx.th;
    let wide = pick(rect.width() < 900.0, 220.0, LIST);
    let side = Rect::from_min_max(rect.min, pos2(rect.left() + wide, rect.bottom()));
    ui.painter().rect_filled(side, 0.0, th.nav);
    widgets::vline(ui, side.right() - 1.0, rect.top(), rect.bottom(), th.line);

    let mut left = false;
    if back {
        let spot = Rect::from_min_size(side.min + vec2(8.0, 12.0), vec2(106.0, 36.0));
        let resp = widgets::click(ui, spot, "leave");
        widgets::speak(&resp, egui::Role::Button, true, "Back to wallets", None);
        widgets::pickable(ui, &th, spot, false, &resp);
        icons::draw(ui.painter(), pos2(side.left() + 26.0, spot.center().y), 16.0, "chevron-left", th.soft);
        widgets::left(ui, side.left() + 42.0, spot.center().y, "Wallets", (BODY, Face::Medium, th.soft));
        left = resp.clicked();
    }

    for (idx, name) in steps.iter().enumerate() {
        let row = Rect::from_min_size(side.min + vec2(8.0, 64.0 + idx as f32 * 40.0), vec2(side.width() - 17.0, 36.0));
        let y = row.center().y;
        if idx == on {
            ui.painter().rect_filled(row, widgets::RADIUS, th.pick);
        }

        match idx < on {
            true => icons::draw(ui.painter(), pos2(side.left() + 30.0, y), 15.0, "check", th.good),
            false => {
                widgets::center(ui, pos2(side.left() + 30.0, y), &(idx + 1).to_string(), (SMALL, Face::MonoMedium, pick(idx == on, th.accent, th.dim)));
            }
        }

        widgets::left(ui, side.left() + 52.0, y, name, (BODY, Face::Medium, pick(idx == on, th.text, th.soft)));
    }

    (Rect::from_min_max(pos2(side.right(), rect.top()), rect.max), left)
}

impl Wizard {
    pub fn new(restoring: bool, suggest: bool) -> Wizard {
        Wizard {
            form: Form::default(),
            step: pick(restoring, Step::Source, Step::Name),
            method: pick(restoring, Method::Short, Method::Fresh),
            restoring,
            show_words: false,
            suggest,
            mark: 0,
            listing: false,
            focus: true,
        }
    }

    #[cfg(feature = "demo")]
    pub fn skip_focus(&mut self) {
        self.focus = false;
    }

    fn order(&self) -> [Step; 3] {
        match self.restoring {
            true => [Step::Source, Step::Name, Step::Password],
            false => [Step::Name, Step::Password, Step::Password],
        }
    }

    fn at(&self) -> usize {
        self.order().iter().position(|s| *s == self.step).unwrap_or(0)
    }

    pub fn go(&mut self, by: isize) {
        self.step = self.order()[self.at().saturating_add_signed(by).min(2)];
        self.focus = true;
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &Ctx, rect: Rect, taken: &[PathBuf], busy: bool, error: &mut Option<String>) -> Outcome {
        let (main, left) = guide(ui, cx, rect, pick(self.restoring, &RESTORED, &FRESH), self.at(), !busy);
        let escaped = !busy && !std::mem::take(&mut self.listing) && ui.input(|i| i.key_pressed(egui::Key::Escape));
        if left || escaped {
            return Outcome::Leave;
        }

        let mut outcome = Outcome::Stay;
        widgets::pane(ui, main, "wizard", vec2(pad(main), 40.0), |ui| {
            widgets::narrow(ui, 712.0, |ui| {
                let mut entered = false;
                ui.add_enabled_ui(!busy, |ui| {
                    entered = match self.step {
                        Step::Source => self.source(ui, cx),
                        Step::Name => self.name(ui, cx),
                        Step::Password => self.password(ui, cx),
                    };
                });
                if let Some(err) = error {
                    ui.add_space(14.0);
                    widgets::note(ui, "triangle-alert", cx.th.bad, err, cx.th.bad);
                }

                ui.add_space(26.0);
                outcome = self.buttons(ui, cx, taken, busy, entered, error);
            });
        });

        outcome
    }

    fn buttons(&mut self, ui: &mut Ui, cx: &Ctx, taken: &[PathBuf], busy: bool, entered: bool, error: &mut Option<String>) -> Outcome {
        let th = cx.th;
        let problem = self.problem(taken);
        let last = self.step == Step::Password;
        let label = pick(last, pick(self.restoring, "Restore wallet", "Create wallet"), "Continue");
        let rect = widgets::row(ui, 40.0);
        let ready = !busy && problem.is_none();
        let main = Button::new(label, Kind::Main).enabled(ready);
        let spot = Rect::from_min_size(rect.min, vec2(main.wide(ui).max(120.0), 40.0));
        let go = main.at(ui, &th, spot).clicked() || (entered && ready);

        let first = self.at() == 0;
        let spot = Rect::from_min_size(pos2(spot.right() + 10.0, rect.top()), vec2(90.0, 40.0));
        let back = Button::new(pick(first, "Cancel", "Back"), Kind::Plain).enabled(!busy).at(ui, &th, spot).clicked();
        let after = pos2(spot.right() + 18.0, rect.center().y);
        if busy {
            widgets::spinner(ui, &th, after, 7.0);
        }

        if let Some(why) = problem.filter(|_| !busy) {
            widgets::left(ui, after.x, after.y, &why, (SMALL, Face::Regular, th.soft));
        }

        if back && first {
            return Outcome::Leave;
        }

        if back {
            *error = None;
            self.go(-1);
        }

        if !go {
            return Outcome::Stay;
        }

        self.advance(error)
    }

    fn advance(&mut self, error: &mut Option<String>) -> Outcome {
        *error = None;
        if self.step == Step::Source && self.method != Method::Keys {
            *error = keys::Mnemonic::restore(&self.phrase()).err().map(|e| e.to_string());
        }

        if error.is_some() {
            return Outcome::Stay;
        }

        if self.step != Step::Password {
            self.go(1);
            return Outcome::Stay;
        }

        match restore_height(&self.form, self.method) {
            Ok(height) => Outcome::Create(self.place(height)),
            Err(()) => {
                self.step = Step::Source;
                Outcome::Stay
            }
        }
    }

    fn place(&self, height: Option<u64>) -> Order {
        let f = &self.form;
        let restore = match self.method {
            Method::Fresh => Restore::Fresh,
            Method::Short | Method::Long => Restore::Seed(self.phrase().to_string()),
            Method::Keys => Restore::Keys {
                address: f.address.clone(),
                view: f.view_key.to_string(),
                spend: Some(f.spend_key.to_string()).filter(|s| !s.trim().is_empty()),
            },
        };

        Order { name: f.name.clone(), password: f.password.clone(), network: f.network.unwrap_or(Network::Mainnet), restore, height, look: f.look.clone() }
    }

    fn phrase(&self) -> Zeroizing<String> {
        let mut out = Zeroizing::new(String::new());
        for word in self.form.words.iter().take(self.method.words()).filter(|w| !w.trim().is_empty()) {
            if !out.is_empty() {
                out.push(' ');
            }

            out.push_str(word.trim());
        }

        out
    }

    fn problem(&self, taken: &[PathBuf]) -> Option<String> {
        match self.step {
            Step::Source => check_restore(&self.form, self.method, self.phrase().split_whitespace().count()),
            Step::Name => check_name(&self.form, taken),
            Step::Password => check_name(&self.form, taken).or_else(|| check_password(&self.form)),
        }
    }

    fn name(&mut self, ui: &mut Ui, cx: &Ctx) -> bool {
        let th = cx.th;
        let mut entered = false;
        widgets::line(ui, 32.0, "Name the wallet", (24.0, Face::Bold, th.text));
        ui.add_space(4.0);
        widgets::para(ui, "The name and icon are how you find it in the list. Only you see them.", BODY, th.soft);
        ui.add_space(22.0);
        widgets::narrow(ui, 480.0, |ui| {
            widgets::label(ui, &th, "Name");
            let resp = Field::new(&mut self.form.name).hint("Savings").fill(ui, &th, 40.0);
            if std::mem::take(&mut self.focus) {
                resp.request_focus();
            }

            entered = widgets::entered(ui, &resp);
            ui.add_space(22.0);
            widgets::label(ui, &th, "Icon");
            picker::grid(ui, cx, &mut self.form.look);
            ui.add_space(22.0);
            widgets::label(ui, &th, "Network");
            let mut net = self.form.network.unwrap_or(Network::Mainnet);
            let rect = Rect::from_min_size(widgets::row(ui, 34.0).min, vec2(240.0, 34.0));
            widgets::segments(ui, &th, rect, &[(Network::Mainnet, "Mainnet"), (Network::Stagenet, "Stagenet")], &mut net);
            self.form.network = Some(net);
            if net == Network::Stagenet {
                ui.add_space(8.0);
                widgets::para(ui, "Stagenet coins are for testing and have no value.", SMALL, th.soft);
            }
        });

        entered
    }

    fn password(&mut self, ui: &mut Ui, cx: &Ctx) -> bool {
        let th = cx.th;
        let mut entered = false;
        widgets::line(ui, 32.0, "Choose a password", (24.0, Face::Bold, th.text));
        ui.add_space(4.0);
        widgets::narrow(ui, 520.0, |ui| {
            widgets::para(ui, "It encrypts the wallet file on this computer, and you type it to unlock the wallet and to send.", BODY, th.soft);
        });
        ui.add_space(22.0);
        widgets::narrow(ui, 480.0, |ui| {
            widgets::label(ui, &th, "Password");
            let resp = Field::new(&mut self.form.password).password().fill(ui, &th, 40.0);
            if std::mem::take(&mut self.focus) {
                resp.request_focus();
            }

            ui.add_space(6.0);
            widgets::para(ui, "At least 8 characters. A few unrelated words work well.", SMALL, th.soft);
            ui.add_space(20.0);
            widgets::label(ui, &th, "Type it again");
            let mismatch = !self.form.confirm.is_empty() && self.form.confirm != self.form.password;
            let resp = Field::new(&mut self.form.confirm).password().error(mismatch).fill(ui, &th, 40.0);
            entered = widgets::entered(ui, &resp);
            ui.add_space(18.0);
            let warn = "Nobody can reset this password. If you forget it, the only way back in is the recovery phrase or the wallet's private keys.";
            widgets::note(ui, "triangle-alert", th.accent, warn, th.text);
        });

        entered
    }

    fn source(&mut self, ui: &mut Ui, cx: &Ctx) -> bool {
        let th = cx.th;
        widgets::line(ui, 32.0, "What are you restoring from?", (24.0, Face::Bold, th.text));
        ui.add_space(14.0);
        let rect = Rect::from_min_size(widgets::row(ui, 34.0).min, vec2(ui.available_width().min(420.0), 34.0));
        widgets::segments(ui, &th, rect, &[(Method::Short, "16 words"), (Method::Long, "25 words"), (Method::Keys, "Private keys")], &mut self.method);
        ui.add_space(14.0);
        match self.method {
            Method::Keys => self.key_fields(ui, cx),
            _ => self.word_fields(ui, cx),
        }

        ui.add_space(20.0);
        self.height_field(ui, cx)
    }

    fn word_fields(&mut self, ui: &mut Ui, cx: &Ctx) {
        let th = cx.th;
        let count = self.method.words();
        self.form.words.resize_with(25, Default::default);
        let kind = pick(count == 16, "Polyseed.", "Classic Monero phrase.");
        widgets::para(ui, &format!("{kind} Type the words or paste them all at once."), BODY, th.soft);
        ui.add_space(12.0);

        let cols = pick(count == 16, 4, 5);
        let cell = vec2(((ui.available_width() + 10.0) / cols as f32).floor(), 48.0);
        let grid = widgets::row(ui, cell.y * count.div_ceil(cols) as f32 - 10.0);
        let mut jump = None;
        let mut list = None;
        for idx in 0..count {
            let min = grid.min + vec2((idx % cols) as f32 * cell.x, (idx / cols) as f32 * cell.y);
            let spot = Rect::from_min_size(min, cell - vec2(10.0, 10.0));
            let picks = self.suggestions(ui, idx);
            let chosen = self.choose_by_key(ui, &picks);
            if self.word_cell(ui, cx, spot, idx) {
                jump = Some(idx);
            }

            if let Some(word) = chosen {
                self.accept(ui, idx, word);
            }

            if !picks.is_empty() && chosen.is_none() {
                list = Some((idx, spot, picks));
            }
        }

        if let Some((idx, spot, picks)) = list {
            self.listing = true;
            if let Some(word) = self.word_list(ui, cx, spot, &picks) {
                self.accept(ui, idx, word);
            }
        }

        if let Some(idx) = jump {
            self.spread(ui, idx);
        }

        ui.add_space(12.0);
        let rect = widgets::row(ui, 24.0);
        let y = rect.center().y;
        icons::draw(ui.painter(), pos2(rect.left() + 8.0, y), 15.0, pick(self.show_words, "eye", "eye-off"), th.soft);
        let end = widgets::left(ui, rect.left() + 26.0, y, pick(self.show_words, "Words are visible.", "Finished words are hidden."), (SMALL, Face::Regular, th.soft)).right();
        if widgets::link(ui, &th, pos2(end + 14.0, y), egui::Align2::LEFT_CENTER, pick(self.show_words, "Hide", "Show")).clicked() {
            self.show_words = !self.show_words;
        }

        ui.add_space(6.0);
        widgets::check(ui, &th, &mut self.suggest, "Suggest English words as I type");
    }

    fn suggestions(&self, ui: &Ui, idx: usize) -> Vec<&'static str> {
        if !self.suggest || !ui.memory(|m| m.has_focus(word_id(idx))) {
            return Vec::new();
        }

        words::suggest(self.method == Method::Long, &self.form.words[idx], 5)
    }

    fn choose_by_key(&mut self, ui: &Ui, picks: &[&'static str]) -> Option<&'static str> {
        if picks.is_empty() {
            return None;
        }

        let key = |key| ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key));
        let step = key(egui::Key::ArrowDown) as usize + key(egui::Key::ArrowUp) as usize * (picks.len() - 1);
        self.mark = (self.mark.min(picks.len() - 1) + step) % picks.len();

        key(egui::Key::Enter).then(|| picks[self.mark])
    }

    fn word_list(&mut self, ui: &Ui, cx: &Ctx, cell: Rect, picks: &[&'static str]) -> Option<&'static str> {
        let th = cx.th;
        let frame = egui::Frame::new().fill(th.nav).stroke(egui::Stroke::new(1.0, th.rim)).corner_radius(widgets::RADIUS).inner_margin(4.0);
        let area = egui::Area::new(egui::Id::unique("word-list")).order(egui::Order::Foreground).fixed_pos(cell.left_bottom() + vec2(0.0, 4.0));

        area.show(ui.ctx(), |ui| {
            frame
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                    ui.set_width(cell.width() - 8.0);
                    let clicked = ui.input(|i| i.pointer.primary_clicked());
                    let mut chosen = None;
                    for (idx, word) in picks.iter().enumerate() {
                        let row = widgets::row(ui, 28.0);
                        let hot = ui.rect_contains_pointer(row);
                        if hot && ui.input(|i| i.pointer.is_moving()) {
                            self.mark = idx;
                        }

                        if idx == self.mark {
                            ui.painter().rect_filled(row, 4.0, th.pick);
                        }

                        widgets::left(ui, row.left() + 8.0, row.center().y, word, (MONO, Face::Mono, th.text));
                        chosen = chosen.or((hot && clicked).then_some(*word));
                    }

                    chosen
                })
                .inner
        })
        .inner
    }

    fn accept(&mut self, ui: &Ui, idx: usize, word: &str) {
        self.form.words[idx] = Zeroizing::new(word.to_string());
        self.mark = 0;
        let last = self.method.words() - 1;
        ui.memory_mut(|m| m.request_focus(word_id((idx + 1).min(last))));
    }

    fn word_cell(&mut self, ui: &mut Ui, cx: &Ctx, rect: Rect, idx: usize) -> bool {
        let th = cx.th;
        let id = word_id(idx);
        let typing = ui.memory(|m| m.has_focus(id));
        ui.painter().rect_filled(rect, widgets::RADIUS, th.field);
        ui.painter().rect_stroke(rect, widgets::RADIUS, egui::Stroke::new(1.0, pick(typing, th.soft, th.rim)), egui::StrokeKind::Inside);
        widgets::right(ui, rect.left() + 28.0, rect.center().y, &(idx + 1).to_string(), (TINY, Face::Mono, th.dim));
        let inner = Rect::from_min_max(pos2(rect.left() + 38.0, rect.top() + 1.0), rect.max - vec2(8.0, 1.0));
        let word: &mut String = &mut self.form.words[idx];
        let edit = egui::TextEdit::singleline(word)
            .id(id)
            .password(!typing && !self.show_words)
            .font(crate::theme::font(MONO, Face::Mono))
            .text_color(th.text)
            .margin(egui::Margin::ZERO)
            .frame(egui::Frame::NONE)
            .align(egui::Align2::LEFT_CENTER)
            .desired_width(inner.width());
        let resp = ui.put(inner, edit);
        if idx == 0 && std::mem::take(&mut self.focus) {
            resp.request_focus();
        }

        if resp.changed() {
            self.mark = 0;
        }

        resp.changed() && self.form.words[idx].contains(char::is_whitespace)
    }

    fn spread(&mut self, ui: &Ui, from: usize) {
        let text: Zeroizing<String> = Zeroizing::new(self.form.words[from].nfc().collect());
        self.form.words[from].zeroize();
        let words: Vec<&str> = text.split_whitespace().collect();
        if from == 0 && words.len() > 1 {
            self.method = match words.len() {
                16 => Method::Short,
                24 | 25 => Method::Long,
                _ => self.method,
            };
        }

        let count = self.method.words();
        for (idx, word) in words.iter().enumerate().take_while(|(idx, _)| from + idx < count) {
            self.form.words[from + idx] = Zeroizing::new(word.to_string());
        }

        let next = (from + words.len()).min(count - 1);
        ui.memory_mut(|m| m.request_focus(word_id(next)));
    }

    fn key_fields(&mut self, ui: &mut Ui, cx: &Ctx) {
        let th = cx.th;
        let f = &mut self.form;
        widgets::narrow(ui, 600.0, |ui| {
            widgets::label(ui, &th, "Primary address");
            Field::new(&mut f.address).hint("4\u{2026}").mono(MONO).rows(2).fill(ui, &th, 58.0);
            ui.add_space(28.0);
            widgets::label(ui, &th, "Private view key");
            Field::new(&mut f.view_key).hint("64 hex characters").mono(MONO).password().fill(ui, &th, 40.0);
            ui.add_space(16.0);
            widgets::label(ui, &th, "Private spend key (optional)");
            Field::new(&mut f.spend_key).hint("Leave empty for a view-only wallet").mono(MONO).password().fill(ui, &th, 40.0);
        });
    }

    fn height_field(&mut self, ui: &mut Ui, cx: &Ctx) -> bool {
        let th = cx.th;
        if self.method == Method::Short {
            widgets::para(ui, "These 16 words already contain the creation date, so Hollow knows where to start scanning.", SMALL, th.soft);
            return false;
        }

        let mut entered = false;
        widgets::label(ui, &th, "Scan from");
        widgets::narrow(ui, 346.0, |ui| {
            let resp = Field::new(&mut self.form.height).hint("Block height, or a date like 2024-05-01").fill(ui, &th, 40.0);
            entered = widgets::entered(ui, &resp);
        });
        ui.add_space(8.0);
        let msg = match self.form.height.trim().is_empty() {
            true => "Use the date you made the wallet or a little before. Leave it empty to scan the whole chain, which takes a long time.",
            false => "Payments before this point won't show up.",
        };
        widgets::narrow(ui, 560.0, |ui| {
            widgets::para(ui, msg, SMALL, th.soft);
        });

        entered
    }
}

pub fn word_id(idx: usize) -> egui::Id {
    egui::Id::unique(("recovery-word", idx))
}

fn restore_height(form: &Form, method: Method) -> Result<Option<u64>, ()> {
    if matches!(method, Method::Fresh | Method::Short) {
        return Ok(None);
    }

    parse_height(form.network.unwrap_or(Network::Mainnet), &form.height)
}

fn parse_height(network: Network, text: &str) -> Result<Option<u64>, ()> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }

    if let Ok(height) = text.replace([',', '_'], "").parse::<u64>() {
        return Ok(Some(height));
    }

    let date = chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d").map_err(|_| ())?;
    let ts = date.and_hms_opt(0, 0, 0).ok_or(())?.and_utc().timestamp().max(0) as u64;

    Ok(Some(keys::height_at(network, ts)))
}

fn check_name(form: &Form, taken: &[PathBuf]) -> Option<String> {
    let name = form.name.trim();
    if name.is_empty() {
        return Some("Name the wallet".into());
    }

    let file = wallet::file_name(name);
    if taken.iter().any(|p| p.file_name().is_some_and(|f| f.to_string_lossy() == file)) {
        return Some("That name is taken".into());
    }

    None
}

fn check_password(form: &Form) -> Option<String> {
    if form.password.chars().count() < MIN_PASSWORD {
        return Some("Password needs 8+ characters".into());
    }

    if form.password != form.confirm {
        return Some("Passwords don't match".into());
    }

    None
}

fn check_restore(form: &Form, method: Method, words: usize) -> Option<String> {
    if restore_height(form, method).is_err() {
        return Some("Scan from should be a number or YYYY-MM-DD".into());
    }

    let complete = match method {
        Method::Short => words == 16,
        Method::Long => words == 24 || words == 25,
        Method::Fresh | Method::Keys => true,
    };
    if !complete {
        return Some(format!("{words} of {} words", method.words()));
    }

    if method == Method::Keys && (form.address.trim().is_empty() || form.view_key.trim().len() != 64) {
        return Some("Enter the address and view key".into());
    }

    None
}
