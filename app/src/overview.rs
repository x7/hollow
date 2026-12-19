use chrono::{DateTime, Local, TimeZone};
use egui::{Align2, Rect, Ui, pos2, vec2};
use hollow_core::amount;
use hollow_core::state::Entry;

use crate::app::{Action, Ctx, live_mark};
use crate::session::Live;
use crate::settings::TOR_PROXY;
use crate::session::Status;
use crate::theme::{BODY, Face, SMALL, TINY, pick};
use crate::wallet::{AddrRow, Maturing, Sub, WalletPage, digits, entry_name, height_text, own_target, shown};
use crate::widgets::{self, Button, DOTS, Kind};
use crate::{icons, network};

const HEAD: f32 = 134.0;
const RAIL: f32 = 412.0;
const RECENT: usize = 30;

impl WalletPage {
    pub fn overview(&mut self, ui: &mut Ui, cx: &mut Ctx, rect: Rect, status: &Status) -> Option<Action> {
        let head = Rect::from_min_size(rect.min, vec2(rect.width(), HEAD));
        self.balance(ui, cx, head, status);
        widgets::hline(ui, rect.left(), rect.right(), head.bottom(), cx.th.line);
        let rest = Rect::from_min_max(pos2(rect.left(), head.bottom() + 1.0), rect.max);
        let (main, side) = widgets::rail(ui, &cx.th, rest, RAIL, 420.0);
        let mut action = None;
        widgets::pane(ui, main, "activity", vec2(pick(main.width() < 600.0, 24.0, 32.0), 8.0), |ui| {
            if side.is_none() && !self.cache.maturing.is_empty() {
                self.unlocking(ui, cx, true);
                ui.add_space(8.0);
            }

            self.activity(ui, cx);
        });
        if let Some(side) = side {
            widgets::pane(ui, side, "facts", vec2(28.0, 8.0), |ui| action = self.facts(ui, cx, status));
        }

        action
    }

    fn balance(&mut self, ui: &mut Ui, cx: &mut Ctx, rect: Rect, status: &Status) {
        let th = cx.th;
        let x = rect.left() + pick(rect.width() < 600.0, 24.0, 32.0);
        let bal = self.cache.balance;
        let account = self.cache.accounts.get(self.account as usize).map(|a| a.label.as_str()).unwrap_or_default();
        let known = pick(status.caught_up(), "Available in", "Last known in");
        widgets::left(ui, x, rect.top() + 36.0, &format!("{known} {account}"), (SMALL, Face::Regular, th.soft));

        let hidden = cx.hidden();
        let full = digits(bal.unlocked);
        let split = full.find('.').map(|at| at + 5).unwrap_or(full.len());
        let (main, tail) = match hidden {
            true => (DOTS, ""),
            false => full.split_at(split),
        };
        let y = rect.top() + 70.0;
        let fresh = status.caught_up();
        let mut end = widgets::left(ui, x, y, main, (34.0, Face::MonoMedium, pick(fresh, th.text, th.soft))).right();
        if !tail.is_empty() {
            end = widgets::left(ui, end + 4.0, y + 6.0, tail, (16.0, Face::Mono, th.soft)).right();
        }

        end = widgets::left(ui, end + 10.0, y + 6.0, "XMR", (BODY, Face::Mono, th.soft)).right();
        let concealed = cx.settings.hide_balance;
        let tip = pick(concealed, "Show balances (Ctrl+H)", "Hide balances (Ctrl+H)");
        if widgets::icon_button(ui, &th, pos2(end + 24.0, y + 5.0), 16.0, pick(concealed, "eye-off", "eye"), tip).clicked() {
            cx.settings.hide_balance = !concealed;
            cx.settings.save(&cx.home);
        }

        let y = rect.top() + 106.0;
        let mut at = x;
        for (value, name) in [(bal.total.saturating_sub(bal.unlocked), "locked"), (bal.total, "total")] {
            let end = widgets::left(ui, at, y, &shown(cx, &digits(value)), (SMALL, Face::Mono, th.text)).right();
            at = widgets::left(ui, end + 7.0, y, name, (SMALL, Face::Regular, th.soft)).right() + 20.0;
        }

        if !fresh {
            at = stale_note(ui, cx, pos2(at, y), &status.live()) + 20.0;
        }

        if concealed {
            widgets::left(ui, at, y, pick(cx.peek, "Visible while you hold Space", "Hold Space to look"), (SMALL, Face::Regular, th.soft));
        }

        self.main_buttons(ui, cx, rect);
    }

    fn main_buttons(&mut self, ui: &Ui, cx: &Ctx, rect: Rect) {
        let top = rect.top() + pick(rect.width() < 620.0, 14.0, 42.0);
        let spot = |back: f32, wide: f32| Rect::from_min_size(pos2(rect.right() - back, top), vec2(wide, 38.0));
        if Button::new("Receive", Kind::Plain).icon("arrow-down-left").at(ui, &cx.th, spot(252.0, 112.0)).clicked() {
            self.sub = Sub::Receive;
        }

        if Button::new("Send", Kind::Main).icon("arrow-up-right").enabled(!self.view_only).at(ui, &cx.th, spot(130.0, 102.0)).clicked() {
            self.sub = Sub::Send;
        }
    }

    fn activity(&mut self, ui: &mut Ui, cx: &Ctx) {
        let th = cx.th;
        if self.cache.history.is_empty() {
            ui.add_space(24.0);
            widgets::line(ui, 24.0, "No transactions yet", (BODY, Face::Medium, th.text));
            widgets::para(ui, &format!("Hollow looks for payments from block {} onwards.", amount::group(self.cache.restore_height)), SMALL, th.soft);
            return;
        }

        let mut day = String::new();
        let mut open = None;
        for entry in self.cache.history.iter().take(RECENT) {
            let when = day_of(entry);
            if when != day {
                ui.add_space(pick(day.is_empty(), 0.0, 4.0));
                widgets::section(ui, &th, &when);
                day = when;
            }

            if activity_row(ui, cx, entry, &self.cache.addresses).clicked() {
                open = Some(entry.hash);
            }
        }

        ui.add_space(8.0);
        let rect = widgets::row(ui, 30.0);
        if widgets::link(ui, &th, rect.left_center(), Align2::LEFT_CENTER, "All history").clicked() {
            self.sub = Sub::History;
        }

        if open.is_some() {
            self.history.open(open);
            self.sub = Sub::History;
        }
    }

    fn unlocking(&self, ui: &mut Ui, cx: &Ctx, brief: bool) {
        let th = cx.th;
        let shown_items = pick(brief, 2, 3);
        widgets::line(ui, 32.0, "Unlocking", (TINY, Face::Medium, th.dim));
        for item in self.cache.maturing.iter().take(shown_items) {
            let rect = widgets::fact(ui, &th, &item.name, &shown(cx, &digits(item.amount)), Face::Mono);
            if brief {
                let wait = short_wait(item);
                let end = rect.left() + widgets::width(ui, &item.name, BODY, Face::Regular);
                widgets::left(ui, end + 10.0, rect.center().y, &wait, (TINY, Face::Regular, th.soft));
            }

            let bar = widgets::row(ui, 9.0);
            let done = (item.done * 10 / item.required.max(1)) as usize;
            widgets::ticks(ui, &th, Rect::from_min_size(bar.min + vec2(0.0, 5.0), vec2(bar.width(), 3.0)), done, 2.0);
            if !brief {
                widgets::line(ui, 30.0, &wait_text(item), (TINY, Face::Regular, th.soft));
            }

            ui.add_space(8.0);
        }

        let more = self.cache.maturing.len().saturating_sub(shown_items);
        if more > 0 {
            widgets::line(ui, 24.0, &format!("And {more} more"), (TINY, Face::Regular, th.soft));
        }
    }

    fn facts(&mut self, ui: &mut Ui, cx: &Ctx, status: &Status) -> Option<Action> {
        let th = cx.th;
        if !self.cache.maturing.is_empty() {
            self.unlocking(ui, cx, false);
            full_rule(ui, cx);
        }

        let head = widgets::line(ui, 32.0, "Your next address", (TINY, Face::Medium, th.dim));
        let next = self.cache.addresses.iter().find(|a| a.index > 0 && !a.used).map(|a| a.address.clone());
        let edge = ui.max_rect().right();
        match next {
            Some(address) => {
                if widgets::copy_button(ui, &th, pos2(edge - 8.0, head.center().y), "Copy address", &address) {
                    self.say("Address copied");
                }

                widgets::address(ui, &th, &address, SMALL);
                widgets::line(ui, 34.0, "Not used yet. Receive always offers a fresh one.", (TINY, Face::Regular, th.soft));
            }
            None => {
                let rect = widgets::row(ui, 34.0);
                if widgets::link(ui, &th, rect.left_center(), Align2::LEFT_CENTER, "Get a fresh address").clicked() {
                    self.sub = Sub::Receive;
                }
            }
        }

        full_rule(ui, cx);
        widgets::line(ui, 32.0, "Connection", (TINY, Face::Medium, th.dim));
        let live = status.live();
        let rect = widgets::row(ui, 24.0);
        let y = rect.center().y;
        match live {
            Live::Synced => widgets::dot(ui, pos2(rect.left() + 4.0, y), th.good),
            _ => live_mark(ui, &th, pos2(rect.left() + 5.0, y), &live),
        }

        widgets::fit(ui, pos2(rect.left() + 18.0, y), Align2::LEFT_CENTER, &connection_text(&live, status), (BODY, Face::Regular, th.text), rect.width() - 18.0);
        let path = format!("{}, {}", widgets::node_host(&status.node), route_text(cx));
        widgets::fit(ui, pos2(rect.left() + 18.0, y + 22.0), Align2::LEFT_CENTER, &path, (SMALL, Face::Regular, th.soft), rect.width() - 18.0);
        ui.add_space(26.0);
        let rect = widgets::row(ui, 40.0);

        widgets::link(ui, &th, rect.left_center(), Align2::LEFT_CENTER, "Change node").clicked().then_some(Action::Settings(1))
    }
}

fn stale_note(ui: &Ui, cx: &Ctx, at: egui::Pos2, live: &Live) -> f32 {
    let th = cx.th;
    let (text, ink) = match live {
        Live::Syncing(done) => (format!("Catching up, {}%. Amounts may still change.", (done * 100.0).floor() as u32), th.accent),
        Live::Trouble(what, _) => (format!("{what}. These are the last known amounts."), th.bad),
        _ => ("Connecting. These are the last known amounts.".to_string(), th.soft),
    };
    live_mark(ui, &th, pos2(at.x + 5.0, at.y), live);

    widgets::left(ui, at.x + 16.0, at.y, &text, (SMALL, Face::Regular, ink)).right()
}

fn connection_text(live: &Live, status: &Status) -> String {
    match live {
        Live::Synced => format!("Up to date at block {}", height_text(status)),
        Live::Syncing(done) => format!("Catching up, {}%", (done * 100.0).floor() as u32),
        Live::Connecting => "Connecting to the node".into(),
        Live::Trouble(what, _) => what.to_string(),
        Live::Locked(_) => "Locked".into(),
    }
}

fn route_text(cx: &Ctx) -> &'static str {
    match route(cx) {
        "Tor" => "through Tor",
        "Proxy" => "through your proxy",
        _ => "direct connection",
    }
}

fn full_rule(ui: &mut Ui, cx: &Ctx) {
    let rect = widgets::row(ui, 1.0);
    widgets::hline(ui, rect.left() - 28.0, rect.right() + 28.0, rect.top().round(), cx.th.line);
    ui.add_space(7.0);
}

pub fn latency_text(net: &network::Network) -> String {
    match (&net.result, net.latency()) {
        (_, Some(ms)) => format!("{ms} ms"),
        (Some(Err(_)), _) => "No answer".into(),
        _ => "Checking".into(),
    }
}

pub fn route(cx: &Ctx) -> &'static str {
    match cx.settings.proxy().as_deref() {
        None => "Direct",
        Some(TOR_PROXY) => "Tor",
        Some(_) => "Proxy",
    }
}

fn short_wait(item: &Maturing) -> String {
    if item.done == 0 {
        return "waiting for a block".into();
    }

    format!("{} of {}", item.done, item.required)
}

fn wait_text(item: &Maturing) -> String {
    if item.done == 0 {
        return "Waiting for its first block".into();
    }

    let left = item.required.saturating_sub(item.done) * 2;

    format!("{} of {} confirmations, about {left} min left", item.done, item.required)
}

pub fn local(ts: u64) -> DateTime<Local> {
    Local.timestamp_opt(ts as i64, 0).single().unwrap_or_default()
}

pub fn day_of(entry: &Entry) -> String {
    let date = local(entry.timestamp).date_naive();
    let today = Local::now().date_naive();
    match (today - date).num_days() {
        ..=0 => "Today".into(),
        1 => "Yesterday".into(),
        2..=300 => date.format("%-d %b").to_string(),
        _ => date.format("%-d %b %Y").to_string(),
    }
}

pub fn progress_text(entry: &Entry) -> Option<String> {
    if entry.pending() {
        return Some("Pending".into());
    }

    entry.locked().then(|| format!("{} of {} confirmations", entry.confirmations, entry.required))
}

pub fn signed(cx: &Ctx, entry: &Entry, rows: &[AddrRow]) -> (String, egui::Color32) {
    let th = cx.th;
    let (sign, ink) = match (entry.failed, entry.outgoing, own_target(entry, rows)) {
        (true, _, _) => ("", th.soft),
        (_, true, None) => ("\u{2212}", th.text),
        (_, true, Some(_)) => ("", th.soft),
        _ => ("+", th.good),
    };

    (pick(cx.hidden(), DOTS.to_string(), format!("{sign}{}", digits(entry.amount))), ink)
}

pub fn arrow(ui: &Ui, cx: &Ctx, at: egui::Pos2, entry: &Entry) {
    let th = cx.th;
    let moving = progress_text(entry).is_some();
    let ink = pick(entry.failed, th.bad, pick(moving, th.accent, th.soft));
    icons::draw(ui.painter(), at, 17.0, pick(entry.outgoing, "arrow-up-right", "arrow-down-left"), ink);
}

fn activity_row(ui: &mut Ui, cx: &Ctx, entry: &Entry, rows: &[AddrRow]) -> egui::Response {
    let th = cx.th;
    let rect = widgets::row(ui, 46.0);
    let resp = widgets::click(ui, rect.expand2(vec2(10.0, -1.0)), ("entry", entry.hash));
    if !ui.is_rect_visible(rect) {
        return resp;
    }

    widgets::pickable(ui, &th, rect.expand2(vec2(10.0, -1.0)), false, &resp);
    let y = rect.center().y;
    arrow(ui, cx, pos2(rect.left() + 9.0, y), entry);
    let (value, ink) = signed(cx, entry, rows);
    let end = widgets::right(ui, rect.right(), y - 8.0, &value, (BODY, Face::MonoMedium, ink)).left();
    let state = progress_text(entry);
    let said = format!("{}, {value} XMR, {}", entry_name(entry, rows), state.clone().unwrap_or_else(|| "confirmed".into()));
    widgets::speak(&resp, egui::Role::Button, true, &said, None);
    let when = state.clone().unwrap_or_else(|| local(entry.timestamp).format("%H:%M").to_string());
    widgets::right(ui, rect.right(), y + 10.0, &when, (TINY, Face::Regular, pick(state.is_some(), th.accent, th.soft)));

    let x = rect.left() + 32.0;
    widgets::fit(ui, pos2(x, y - 8.0), Align2::LEFT_CENTER, &entry_name(entry, rows), (BODY, Face::Medium, th.text), end - x - 12.0);
    let (note, face) = match (entry.outgoing, entry.to.first()) {
        (true, Some((addr, _))) => (widgets::short(addr), Face::Mono),
        (true, None) => ("Recipient not recorded".into(), Face::Regular),
        (false, _) => ("Received".into(), Face::Regular),
    };
    widgets::left(ui, x, y + 10.0, &note, (TINY, face, th.soft));

    resp
}
