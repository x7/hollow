use egui::{Align2, Rect, Ui, pos2, vec2};
use hollow_core::amount;
use hollow_core::state::{Entry, Hash};

use crate::app::{Action, Ctx};
use crate::overview::{arrow, day_of, local, progress_text, signed};
use crate::theme::{BODY, Face, MONO, SMALL, TINY, pick};
use crate::wallet::{AddrRow, WalletPage, digits, entry_name, shown};
use crate::widgets::{self, Button, Field, Kind};

const RAIL: f32 = 372.0;
const ROW: f32 = 37.0;

#[derive(Default)]
pub struct HistoryView {
    filter: u8,
    find: String,
    pub picked: Option<Hash>,
    show_key: bool,
}

impl HistoryView {
    pub fn open(&mut self, hash: Option<Hash>) {
        *self = HistoryView { picked: hash, ..Default::default() };
    }

    fn matches(&self, entry: &Entry, rows: &[AddrRow]) -> bool {
        if (self.filter == 1 && entry.outgoing) || (self.filter == 2 && !entry.outgoing) {
            return false;
        }

        let want = self.find.trim().to_lowercase();
        if want.is_empty() {
            return true;
        }

        let own = entry.indexes.iter().filter_map(|i| rows.iter().find(|r| r.index == *i)).any(|r| r.address.to_lowercase().contains(&want));
        let paid = entry.to.iter().any(|(addr, _)| addr.to_lowercase().contains(&want));

        own || paid || entry_name(entry, rows).to_lowercase().contains(&want) || hex::encode(entry.hash).contains(&want)
    }
}

impl WalletPage {
    pub fn history_page(&mut self, ui: &mut Ui, cx: &Ctx, rect: Rect) -> Option<Action> {
        let picked = self.cache.history.iter().find(|e| Some(e.hash) == self.history.picked).cloned();
        let Some(entry) = picked else {
            self.history_list(ui, cx, rect);
            return None;
        };

        let (main, side) = widgets::rail(ui, &cx.th, rect, RAIL, 460.0);
        if side.is_some() {
            self.history_list(ui, cx, main);
        }

        self.inspector(ui, cx, side.unwrap_or(main), &entry);

        None
    }

    fn history_list(&mut self, ui: &mut Ui, cx: &Ctx, rect: Rect) {
        let th = cx.th;
        let head = Rect::from_min_size(rect.min, vec2(rect.width(), 108.0));
        let (x, right) = (rect.left() + 32.0, rect.right() - 28.0);
        widgets::left(ui, x, rect.top() + 34.0, "History", (20.0, Face::Bold, th.text));
        let spot = Rect::from_min_max(pos2(right - 216.0, rect.top() + 18.0), pos2(right, rect.top() + 50.0));
        widgets::segments(ui, &th, spot, &[(0, "All"), (1, "In"), (2, "Out")], &mut self.history.filter);
        let spot = Rect::from_min_max(pos2(x, rect.top() + 66.0), pos2(right, rect.top() + 102.0));
        Field::new(&mut self.history.find).hint("Search by label, address or transaction ID").icon("search").at(ui, &th, spot);

        let list = Rect::from_min_max(pos2(rect.left() + 4.0, head.bottom()), rect.max);
        let mut picked = None;
        widgets::pane(ui, list, "entries", vec2(28.0, 4.0), |ui| {
            let mut month = String::new();
            let mut count = 0;
            for entry in self.cache.history.iter().filter(|e| self.history.matches(e, &self.cache.addresses)) {
                let name = month_of(entry);
                if name != month {
                    widgets::section(ui, &th, &name);
                    month = name;
                }

                count += 1;
                if history_row(ui, cx, entry, &self.cache.addresses, self.history.picked == Some(entry.hash)) {
                    picked = Some(entry.hash);
                }
            }

            if count == 0 {
                ui.add_space(20.0);
                let msg = pick(self.cache.history.is_empty(), "No transactions yet.", "Nothing matches that search.");
                widgets::para(ui, msg, BODY, th.soft);
            }
        });
        if picked.is_some() {
            self.history.picked = picked;
            self.history.show_key = false;
        }
    }

    fn inspector(&mut self, ui: &mut Ui, cx: &Ctx, rect: Rect, entry: &Entry) {
        let th = cx.th;
        ui.painter().rect_filled(Rect::from_min_max(rect.min + vec2(1.0, 0.0), rect.max), 0.0, th.nav);
        let foot = rect.bottom() - 68.0;
        let body = Rect::from_min_max(rect.min, pos2(rect.right(), pick(entry.height.is_some(), foot, rect.bottom())));
        let mut close = false;
        widgets::pane(ui, body, "inspector", vec2(24.0, 18.0), |ui| {
            let head = widgets::line(ui, 32.0, &entry_name(entry, &self.cache.addresses), (BODY, Face::Medium, th.soft));
            close = widgets::icon_button(ui, &th, pos2(ui.max_rect().right() - 8.0, head.center().y), 15.0, "x", "Close").clicked();
            self.amounts(ui, cx, entry);
            ui.add_space(10.0);
            widgets::rule(ui, &th);
            ui.add_space(10.0);
            self.ids(ui, cx, entry);
        });
        let escaped = self.modal.is_none() && ui.input(|i| i.key_pressed(egui::Key::Escape));
        if close || escaped {
            self.history.picked = None;
        }

        if entry.height.is_none() {
            return;
        }

        let spot = Rect::from_min_size(pos2(rect.left() + 24.0, foot + 12.0), vec2(rect.width() - 48.0, 36.0));
        if Button::new("Open in block explorer", Kind::Plain).icon("external-link").at(ui, &th, spot).clicked() {
            let url = format!("{}{}", explorer(&self.network), hex::encode(entry.hash));
            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
        }
    }

    fn amounts(&self, ui: &mut Ui, cx: &Ctx, entry: &Entry) {
        let th = cx.th;
        let (value, ink) = signed(cx, entry, &self.cache.addresses);
        let rect = widgets::row(ui, 34.0);
        let room = rect.width() - 46.0;
        let size = (26.0 * room / widgets::width(ui, &value, 26.0, Face::MonoMedium)).clamp(15.0, 26.0);
        let end = widgets::left(ui, rect.left(), rect.center().y, &value, (size, Face::MonoMedium, ink)).right();
        widgets::left(ui, end + 8.0, rect.center().y + 3.0, "XMR", (SMALL, Face::Mono, th.soft));

        let when = local(entry.timestamp).format("%H:%M");
        let (icon, tint, state) = match (entry.failed, progress_text(entry)) {
            (true, _) => ("triangle-alert", th.bad, "Never confirmed. The coins are back in your balance.".to_string()),
            (_, Some(text)) => ("history", th.accent, format!("{text}, {} at {when}", day_of(entry).to_lowercase())),
            (_, None) => ("check", th.good, format!("Confirmed, {} at {when}", day_of(entry).to_lowercase())),
        };
        ui.add_space(6.0);
        widgets::note(ui, icon, tint, &state, th.soft);
        ui.add_space(12.0);
        widgets::rule(ui, &th);
        ui.add_space(10.0);
        if entry.outgoing {
            widgets::fact(ui, &th, "Network fee", &shown(cx, &digits(entry.fee)), Face::Mono);
            widgets::fact(ui, &th, "Total", &shown(cx, &digits(entry.amount.saturating_add(entry.fee))), Face::Mono);
        }

        widgets::fact(ui, &th, "Confirmations", &amount::group(entry.confirmations), Face::Mono);
        widgets::fact(ui, &th, "Block", &entry.height.map(amount::group).unwrap_or_else(|| "Not yet".into()), Face::Mono);
        widgets::fact(ui, &th, "Date", &local(entry.timestamp).format("%-d %b %Y, %H:%M").to_string(), Face::Regular);
    }

    fn ids(&mut self, ui: &mut Ui, cx: &Ctx, entry: &Entry) {
        let th = cx.th;
        let mut copied = false;
        let name = pick(entry.to.len() > 1, "Recipients", "Recipient");
        for (idx, (addr, value)) in entry.to.iter().enumerate() {
            let title = pick(entry.to.len() > 1, format!("Recipient {}", idx + 1), name.to_string());
            copied |= widgets::copy_block(ui, &th, &title, addr);
            if entry.to.len() > 1 {
                widgets::fact(ui, &th, "Amount", &shown(cx, &digits(*value)), Face::Mono);
            }
        }

        let own = entry.indexes.first().filter(|_| !entry.outgoing).and_then(|i| self.cache.addresses.iter().find(|r| r.index == *i));
        if let Some(row) = own {
            copied |= widgets::copy_block(ui, &th, "Received on", &row.address);
        }

        copied |= widgets::copy_block(ui, &th, "Transaction ID", &hex::encode(entry.hash));
        if !entry.tx_key.is_empty() {
            copied |= self.tx_key(ui, cx, &entry.tx_key);
        }

        if copied {
            self.say("Copied");
        }
    }

    fn tx_key(&mut self, ui: &mut Ui, cx: &Ctx, key: &str) -> bool {
        let th = cx.th;
        let mut copied = false;
        if self.history.show_key {
            copied = widgets::copy_block(ui, &th, "Transaction key", key);
        }

        if !self.history.show_key {
            let head = widgets::line(ui, 28.0, "Transaction key", (SMALL, Face::Regular, th.soft));
            copied = widgets::copy_button(ui, &th, pos2(ui.max_rect().right() - 8.0, head.center().y), "Copy transaction key", key);
            let rect = widgets::row(ui, 24.0);
            widgets::left(ui, rect.left(), rect.center().y, &"\u{2022}".repeat(24), (MONO, Face::Mono, th.soft));
            if widgets::link(ui, &th, rect.right_center(), Align2::RIGHT_CENTER, "Show").clicked() {
                self.history.show_key = true;
            }
        }

        widgets::para(ui, "Proves you made this payment. Keep it private.", TINY, th.soft);

        copied
    }
}

fn explorer(network: &str) -> &'static str {
    match network {
        "stagenet" => "https://stagenet.xmrchain.net/tx/",
        "testnet" => "https://testnet.xmrchain.net/tx/",
        _ => "https://xmrchain.net/tx/",
    }
}

fn month_of(entry: &Entry) -> String {
    let date = local(entry.timestamp);
    let same = date.format("%Y").to_string() == chrono::Local::now().format("%Y").to_string();

    date.format(pick(same, "%B", "%B %Y")).to_string()
}

fn history_row(ui: &mut Ui, cx: &Ctx, entry: &Entry, rows: &[AddrRow], on: bool) -> bool {
    let th = cx.th;
    let rect = widgets::row(ui, ROW);
    let back = rect.expand2(vec2(10.0, -0.5));
    let resp = widgets::click(ui, back, ("entry", entry.hash));
    if !ui.is_rect_visible(rect) {
        return false;
    }

    widgets::pickable(ui, &th, back, on, &resp);
    let y = rect.center().y;
    let (value, ink) = signed(cx, entry, rows);
    let state = progress_text(entry).unwrap_or_else(|| day_of(entry));
    widgets::speak(&resp, egui::Role::Row, true, &format!("{}, {value} XMR, {state}", entry_name(entry, rows)), Some(on));
    let left = widgets::right(ui, rect.right(), y, &value, (BODY, Face::MonoMedium, ink)).left();
    arrow(ui, cx, pos2(rect.left() + 9.0, y), entry);

    let middle = rect.left() + (rect.width() * 0.41).round();
    let x = rect.left() + 32.0;
    let end = widgets::fit(ui, pos2(x, y), Align2::LEFT_CENTER, &entry_name(entry, rows), (BODY, Face::Medium, th.text), middle - x - 12.0).right();
    if let Some((addr, _)) = entry.to.first().filter(|_| middle - end > 130.0) {
        widgets::left(ui, end + 12.0, y, &widgets::short(addr), (TINY, Face::Mono, th.soft));
    }

    let room = left - middle - 14.0;
    if let Some(text) = progress_text(entry) {
        let bar = Rect::from_min_size(pos2(middle, y - 5.0), vec2(78.0, 10.0));
        widgets::ticks(ui, &th, bar, (entry.confirmations * 10 / entry.required.max(1)) as usize, 1.6);
        widgets::fit(ui, pos2(middle + 90.0, y), Align2::LEFT_CENTER, text.trim_end_matches(" confirmations"), (TINY, Face::Regular, th.accent), room - 90.0);

        return resp.clicked();
    }

    let when = format!("{}, {}", day_of(entry), local(entry.timestamp).format("%H:%M"));
    widgets::fit(ui, pos2(middle, y), Align2::LEFT_CENTER, &when, (SMALL, Face::Regular, th.soft), room);

    resp.clicked()
}
