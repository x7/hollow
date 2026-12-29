use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

use egui::{Align2, Rect, Ui, pos2, vec2};
use hollow_core::amount;
use hollow_core::state::{Balance, Entry, LOCK_BLOCKS, WalletState};
use hollow_core::wallet::Wallet;
use zeroize::Zeroizing;

use crate::app::{Action, Ctx};
use crate::history::HistoryView;
use crate::home::live_text;
use crate::icons;
use crate::manage::Modal;
use crate::receive::Receive;
use crate::send::SendFlow;
use crate::session::{Cmd, Live, Reply, Session, Status};
use crate::theme::{BODY, Face, SMALL, TINY, pick};
use crate::widgets::{self, Button, DOTS, Field, Kind};

const SIDE: f32 = 232.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Sub {
    Overview,
    History,
    Send,
    Receive,
    Manage,
}

const PAGES: [(Sub, &str, &str, egui::Key); 5] = [
    (Sub::Overview, "Overview", "layout-dashboard", egui::Key::F1),
    (Sub::Send, "Send", "arrow-up-right", egui::Key::F2),
    (Sub::Receive, "Receive", "arrow-down-left", egui::Key::F3),
    (Sub::Manage, "Wallet", "key-round", egui::Key::F4),
    (Sub::History, "History", "history", egui::Key::F5),
];
const ORDER: [usize; 5] = [0, 4, 1, 2, 3];

pub struct Account {
    pub label: String,
    pub balance: Balance,
}

pub struct Maturing {
    pub name: String,
    pub amount: u64,
    pub done: u64,
    pub required: u64,
}

#[derive(Default)]
pub struct Cache {
    rev: u64,
    account: u32,
    pub balance: Balance,
    pub history: Vec<Entry>,
    pub accounts: Vec<Account>,
    pub addresses: Vec<AddrRow>,
    pub maturing: Vec<Maturing>,
    pub restore_height: u64,
    pub can_spend: bool,
    pub has_seed: bool,
    pub polyseed: bool,
    pub loaded: bool,
}

pub struct AddrRow {
    pub index: u32,
    pub label: String,
    pub address: String,
    pub received: u64,
    pub used: bool,
}

impl AddrRow {
    pub fn name(&self) -> String {
        match (self.label.is_empty(), self.index) {
            (false, _) => self.label.clone(),
            (true, 0) => "Primary address".into(),
            (true, i) => format!("Subaddress {i}"),
        }
    }
}

pub enum Job {
    Revealed(Result<Vec<(String, Zeroizing<String>)>, String>),
    Password(Result<(), String>),
    Cleared(Result<(), String>),
    Removed(Result<(), String>),
    Unlocked(Result<Wallet, String>),
}

struct Toast {
    msg: String,
    since: Option<f64>,
    secs: f64,
}

pub struct WalletPage {
    pub path: PathBuf,
    pub name: String,
    pub network: String,
    pub view_only: bool,
    pub session: Option<Session>,
    pub account: u32,
    pub sub: Sub,
    pub cache: Cache,
    pub modal: Option<Modal>,
    pub opener: Option<(egui::Id, u8)>,
    pub job: Option<Receiver<Job>>,
    pub unlock: String,
    pub unlock_error: Option<String>,
    pub idle: Option<u32>,
    focus: bool,
    toast: Option<Toast>,
    pub send: SendFlow,
    pub receive: Receive,
    pub history: HistoryView,
}

impl WalletPage {
    pub fn new(ctx: &egui::Context, cx: &Ctx, wallet: Wallet) -> WalletPage {
        let network = hollow_core::keys::network_name(wallet.network()).to_string();
        let path = wallet.path().to_path_buf();
        let name = wallet.name().to_string();
        let view_only = !wallet.keys.can_spend();
        let session = Session::start(&cx.rt, ctx.clone(), wallet, cx.settings.node(&network), cx.settings.proxy());

        WalletPage::with(path, name, network, view_only, session)
    }

    fn with(path: PathBuf, name: String, network: String, view_only: bool, session: Session) -> WalletPage {
        WalletPage {
            send: SendFlow::new(0, &network),
            path,
            name,
            network,
            view_only,
            session: Some(session),
            account: 0,
            sub: Sub::Overview,
            cache: Cache::default(),
            modal: None,
            opener: None,
            job: None,
            unlock: String::new(),
            unlock_error: None,
            idle: None,
            focus: true,
            toast: None,
            receive: Receive::default(),
            history: HistoryView::default(),
        }
    }

    #[cfg(feature = "demo")]
    pub fn fixed(wallet: Wallet, status: Status) -> WalletPage {
        let network = hollow_core::keys::network_name(wallet.network()).to_string();
        let (path, name, view_only) = (wallet.path().to_path_buf(), wallet.name().to_string(), !wallet.keys.can_spend());

        WalletPage::with(path, name, network, view_only, Session::fixed(wallet, status))
    }

    pub fn lock(&mut self, idle: Option<u32>) {
        if self.session.is_none() {
            return;
        }

        self.session = None;
        self.modal = None;
        self.cache = Cache::default();
        self.send = SendFlow::new(self.account, &self.network);
        self.sub = Sub::Overview;
        self.toast = None;
        self.receive = Receive::default();
        self.history = HistoryView::default();
        self.unlock.clear();
        self.unlock_error = None;
        self.idle = idle;
        self.focus = true;
    }

    pub fn live(&self) -> Live {
        self.session.as_ref().map(|s| s.status().live()).unwrap_or(Live::Locked(self.idle))
    }

    pub fn restore_height(&self) -> Option<u64> {
        let session = self.session.as_ref()?;
        session.wallet.try_lock().ok().map(|w| w.state.restore_height).or_else(|| self.cache.loaded.then_some(self.cache.restore_height))
    }

    pub fn set_node(&mut self, url: &str, proxy: Option<String>) {
        if let Some(session) = &self.session {
            session.send(Cmd::Node(url.to_string(), proxy));
        }
    }

    fn refresh(&mut self, status: &Status) {
        let Some(session) = &self.session else { return };
        if self.cache.loaded && self.cache.rev == status.rev && self.cache.account == self.account {
            return;
        }

        let guard = session.wallet.lock().expect("wallet lock");
        let state = &guard.state;
        let account = self.account.min(state.accounts.len().saturating_sub(1) as u32);
        let acct = &state.accounts[account as usize];
        let addresses: Vec<AddrRow> = (0..acct.labels.len() as u32)
            .map(|index| AddrRow {
                index,
                label: acct.labels[index as usize].clone(),
                address: guard.keys.address(account, index).to_string(),
                received: state.received_by(account, index),
                used: state.used(account, index),
            })
            .collect();
        let history = state.history(account);
        self.cache = Cache {
            rev: status.rev,
            account,
            balance: state.balance(account),
            maturing: maturing(state, account, &history, &addresses),
            history,
            accounts: state.accounts.iter().zip(0..).map(|(a, idx)| Account { label: a.label.clone(), balance: state.balance(idx) }).collect(),
            addresses,
            restore_height: state.restore_height,
            can_spend: guard.keys.can_spend(),
            has_seed: guard.has_seed(),
            polyseed: guard.is_polyseed(),
            loaded: true,
        };
        self.account = account;
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &mut Ctx, rect: Rect) -> Option<Action> {
        if let Some(action) = self.poll_job(ui, cx) {
            return Some(action);
        }

        if self.session.is_none() {
            return self.locked(ui, cx, rect);
        }

        crate::network::watch(ui.ctx(), cx, &self.network);
        let status = self.session.as_ref().map(|s| s.status()).unwrap_or_default();
        self.refresh(&status);
        self.poll_replies();
        self.shortcuts(ui);

        let wide = pick(rect.width() < 900.0, 200.0, SIDE);
        let side = Rect::from_min_max(rect.min, pos2(rect.left() + wide, rect.bottom()));
        let main = Rect::from_min_max(pos2(side.right(), rect.top()), rect.max);
        let mut action = self.sidebar(ui, cx, side, &status);
        if self.session.is_none() {
            return None;
        }

        let picked = match self.sub {
            Sub::Overview => self.overview(ui, cx, main, &status),
            Sub::History => self.history_page(ui, cx, main),
            Sub::Send => self.send_page(ui, cx, main, &status),
            Sub::Receive => self.receive_page(ui, cx, main),
            Sub::Manage => self.manage(ui, cx, main, &status),
        };
        action = picked.or(action);
        self.modal_ui(ui, cx, &status);
        self.toast_ui(ui, cx, main);

        action
    }

    fn shortcuts(&mut self, ui: &Ui) {
        if self.modal.is_some() || !ui.is_enabled() {
            return;
        }

        for (sub, _, _, key) in PAGES {
            if ui.input(|i| i.key_pressed(key)) {
                self.sub = sub;
            }
        }
    }

    fn poll_replies(&mut self) {
        let Some(reply) = self.session.as_ref().and_then(|s| s.poll()) else { return };
        let sent = matches!(reply, Reply::Submitted(Ok(_)));
        self.send.reply(reply);
        if sent {
            self.cache.loaded = false;
        }

        if sent && self.sub != Sub::Send {
            self.say("Transaction sent");
        }
    }

    pub fn say(&mut self, msg: &str) {
        self.say_for(msg, 2.2);
    }

    pub fn say_for(&mut self, msg: &str, secs: f64) {
        self.toast = Some(Toast { msg: msg.to_string(), since: None, secs });
    }

    fn toast_ui(&mut self, ui: &Ui, cx: &Ctx, rect: Rect) {
        let th = cx.th;
        let now = ui.input(|i| i.time);
        let Some(Toast { msg, since, secs }) = &mut self.toast else { return };
        if now - *since.get_or_insert(now) > *secs {
            self.toast = None;
            return;
        }

        let size = vec2(widgets::width(ui, msg, BODY, Face::Medium) + 56.0, 40.0);
        let lift = pick(self.sub == Sub::Send, 200.0, 44.0);
        let spot = Rect::from_center_size(pos2(rect.center().x, rect.bottom() - lift), size);
        ui.painter().rect(spot, widgets::RADIUS, th.raised, egui::Stroke::new(1.0, th.rim), egui::StrokeKind::Inside);
        icons::draw(ui.painter(), pos2(spot.left() + 22.0, spot.center().y), 15.0, "check", th.good);
        widgets::left(ui, spot.left() + 38.0, spot.center().y, msg, (BODY, Face::Medium, th.text));
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
    }

    fn sidebar(&mut self, ui: &mut Ui, cx: &Ctx, rect: Rect, status: &Status) -> Option<Action> {
        let th = cx.th;
        ui.painter().rect_filled(rect, 0.0, th.nav);
        widgets::vline(ui, rect.right() - 1.0, rect.top(), rect.bottom(), th.line);
        let waiting = self.cache.history.iter().filter(|e| e.pending() || e.locked()).count();
        let slot = |n: usize| Rect::from_min_size(rect.min + vec2(8.0, 12.0 + n as f32 * 34.0), vec2(rect.width() - 17.0, 32.0));
        for (n, idx) in ORDER.into_iter().enumerate() {
            let (sub, name, icon, key) = PAGES[idx];
            let on = self.sub == sub;
            let row = slot(n);
            let resp = side_row(ui, cx, row, name, icon, on);
            if resp.clicked() {
                self.sub = sub;
            }

            if sub == Sub::History && waiting > 0 {
                widgets::right(ui, row.right() - 10.0, row.center().y, &waiting.to_string(), (TINY, Face::Mono, th.soft));
            }

            resp.on_hover_text(key.name());
        }

        if side_row(ui, cx, slot(5), "Lock", "lock", false).on_hover_text("Ctrl+L locks every wallet").clicked() {
            self.lock(None);
            return None;
        }

        let top = slot(6).top() + 12.0;
        let foot = rect.bottom() - 58.0;
        self.accounts(ui, cx, Rect::from_min_max(pos2(rect.left(), top), pos2(rect.right() - 1.0, foot)));

        network_block(ui, cx, Rect::from_min_max(pos2(rect.left(), foot), rect.max), status).then_some(Action::Settings(1))
    }

    fn accounts(&mut self, ui: &mut Ui, cx: &Ctx, rect: Rect) {
        let th = cx.th;
        let y = rect.top() + 14.0;
        widgets::left(ui, rect.left() + 18.0, y, "Accounts", (TINY, Face::Medium, th.dim));
        if widgets::icon_button(ui, &th, pos2(rect.right() - 24.0, y), 14.0, "plus", "New account").clicked() {
            self.modal = Some(Modal::NewAccount { label: String::new() });
        }

        let mut chosen = None;
        let area = Rect::from_min_max(pos2(rect.left(), y + 14.0), rect.max);
        widgets::pane(ui, area, "accounts", vec2(8.0, 0.0), |ui| {
            for (idx, account) in self.cache.accounts.iter().enumerate() {
                let row = widgets::row(ui, 32.0);
                let on = idx as u32 == self.account;
                let resp = widgets::click(ui, row, ("account", idx));
                widgets::pickable(ui, &th, row, false, &resp);
                let ink = pick(on, th.text, th.soft);
                let y = row.center().y;
                let total = shown(cx, &amount::format_short(account.balance.total, 4));
                widgets::speak(&resp, egui::Role::Tab, true, &format!("Account {}, {total} XMR", account.label), Some(on));
                let end = widgets::right(ui, row.right() - 10.0, y, &total, (SMALL, Face::Mono, ink)).left();
                let name = pick(on, Face::Medium, Face::Regular);
                widgets::fit(ui, pos2(row.left() + 10.0, y), Align2::LEFT_CENTER, &account.label, (BODY, name, ink), end - row.left() - 20.0);
                if resp.clicked() {
                    chosen = Some(idx as u32);
                }
            }
        });
        if let Some(idx) = chosen.filter(|idx| *idx != self.account) {
            self.account = idx;
            self.cache.loaded = false;
            self.receive = Receive::default();
            self.history = HistoryView::default();
            self.send = SendFlow::new(idx, &self.network);
        }
    }

    fn locked(&mut self, ui: &mut Ui, cx: &mut Ctx, rect: Rect) -> Option<Action> {
        let th = cx.th;
        let mut action = None;
        let tall = pick(self.unlock_error.is_some(), 318.0, 290.0);
        let card = Rect::from_center_size(pos2(rect.center().x, rect.center().y - 20.0), vec2(420.0, tall));
        ui.painter().rect(card, 8.0, th.nav, egui::Stroke::new(1.0, th.rim), egui::StrokeKind::Inside);
        ui.scope_builder(egui::UiBuilder::new().max_rect(card.shrink(32.0)), |ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            let head = widgets::row(ui, 44.0);
            let look = cx.look(&self.path);
            icons::draw(ui.painter(), pos2(head.left() + 13.0, head.center().y), 26.0, &look.icon, pick(cx.settings.accents, look.tint(th.dark), None).unwrap_or(th.text));
            widgets::fit(ui, pos2(head.left() + 42.0, head.center().y - 11.0), Align2::LEFT_CENTER, &self.name, (18.0, Face::Bold, th.text), head.width() - 42.0);
            widgets::left(ui, head.left() + 42.0, head.center().y + 12.0, &live_text(&Live::Locked(self.idle)), (SMALL, Face::Regular, th.soft));
            ui.add_space(22.0);
            widgets::label(ui, &th, "Password");
            let busy = self.job.is_some();
            let resp = ui.add_enabled_ui(!busy, |ui| Field::new(&mut self.unlock).password().error(self.unlock_error.is_some()).fill(ui, &th, 40.0)).inner;
            if !busy && std::mem::take(&mut self.focus) {
                resp.request_focus();
            }

            if let Some(err) = &self.unlock_error {
                ui.add_space(8.0);
                widgets::note(ui, "triangle-alert", th.bad, err, th.bad);
            }

            ui.add_space(16.0);
            let ready = !busy && !self.unlock.is_empty();
            let go = Button::new(pick(busy, "Unlocking", "Unlock"), Kind::Main).enabled(ready).fill(ui, &th, 40.0).clicked();
            if (go || widgets::entered(ui, &resp)) && ready {
                self.start_unlock(cx);
            }

            ui.add_space(8.0);
            if Button::new("Close tab", Kind::Bare).enabled(!busy).fill(ui, &th, 36.0).clicked() {
                action = Some(Action::Close);
            }
        });

        action
    }

    fn start_unlock(&mut self, cx: &Ctx) {
        let (tx, rx) = channel();
        let path = self.path.clone();
        let password = Zeroizing::new(std::mem::take(&mut self.unlock));
        self.unlock_error = None;
        cx.rt.spawn_blocking(move || {
            let res = Wallet::open(&path, &password).map_err(|e| e.to_string());
            let _ = tx.send(Job::Unlocked(res));
        });
        self.job = Some(rx);
    }

    fn poll_job(&mut self, ui: &Ui, cx: &mut Ctx) -> Option<Action> {
        let job = self.job.as_ref()?.try_recv().ok()?;
        self.job = None;
        match job {
            Job::Unlocked(Ok(wallet)) => {
                cx.recent.record(&cx.home, wallet.path(), false);
                self.session = Some(Session::start(&cx.rt, ui.ctx().clone(), wallet, cx.settings.node(&self.network), cx.settings.proxy()));
                self.cache = Cache::default();
            }
            Job::Unlocked(Err(err)) => {
                self.unlock_error = Some(err);
                self.focus = true;
            }
            Job::Revealed(res) => self.revealed(res),
            Job::Password(res) => self.password_done(res),
            Job::Removed(Ok(())) => {
                cx.recent.forget(&cx.home, &self.path);
                cx.looks.forget(&cx.home, &self.path);
                return Some(Action::Close);
            }
            Job::Cleared(res) => self.cleared(res),
            Job::Removed(Err(err)) => self.cleared(Err(err)),
        }

        None
    }

    pub fn choose_account(&mut self, label: &str) {
        let Some(session) = &self.session else { return };
        let mut guard = session.wallet.lock().expect("wallet lock");
        self.account = guard.new_account(label);
        let _ = guard.save();
        drop(guard);
        self.cache.loaded = false;
        self.receive = Receive::default();
        self.history = HistoryView::default();
        self.send = SendFlow::new(self.account, &self.network);
    }
}

fn maturing(state: &WalletState, account: u32, history: &[Entry], rows: &[AddrRow]) -> Vec<Maturing> {
    let incoming = history.iter().filter(|e| !e.failed && e.locked()).map(|e| Maturing {
        name: entry_name(e, rows),
        amount: e.amount,
        done: e.confirmations,
        required: e.required,
    });
    let change = state.txs.iter().filter(|(k, t)| !t.failed && (t.height.is_some() || state.holds_coins(k))).filter_map(|(_, t)| {
        let sent = t.sent.as_ref().filter(|s| s.account == account && s.change > 0)?;
        let done = t.height.map(|h| state.tip.saturating_sub(h) + 1).unwrap_or(0);

        (done < LOCK_BLOCKS).then(|| Maturing { name: "Change from a payment".into(), amount: sent.change, done, required: LOCK_BLOCKS })
    });
    let mut out: Vec<Maturing> = incoming.chain(change).chain(moved(state, account, rows)).collect();
    out.sort_by_key(|m| m.required.saturating_sub(m.done));

    out
}

// Money on its way to one of this wallet's own addresses. Once it's in a block, the account that got it from another one lists it as incoming.
fn moved(state: &WalletState, account: u32, rows: &[AddrRow]) -> Vec<Maturing> {
    let mut out = Vec::new();
    for (key, info) in &state.txs {
        let Some(sent) = info.sent.as_ref().filter(|s| !info.failed && !s.own.is_empty()) else { continue };
        let done = match info.height {
            Some(height) if sent.account == account => state.tip.saturating_sub(height) + 1,
            None if state.holds_coins(key) => 0,
            _ => continue,
        };
        if done >= LOCK_BLOCKS {
            continue;
        }

        out.extend(sent.own.iter().filter(|o| o.account == account).map(|o| Maturing { name: address_name(o.index, rows), amount: o.amount, done, required: LOCK_BLOCKS }));
    }

    out
}

pub fn side_row(ui: &Ui, cx: &Ctx, rect: Rect, name: &str, icon: &str, on: bool) -> egui::Response {
    let th = cx.th;
    let resp = widgets::click(ui, rect, ("page", name));
    widgets::speak(&resp, egui::Role::Tab, true, name, Some(on));
    widgets::pickable(ui, &th, rect, on, &resp);
    let y = rect.center().y;
    icons::draw(ui.painter(), pos2(rect.left() + 19.0, y), 17.0, icon, pick(on, th.accent, th.soft));
    widgets::left(ui, rect.left() + 38.0, y, name, (BODY, Face::Medium, pick(on || resp.hovered(), th.text, th.soft)));

    resp
}

pub fn height_text(status: &Status) -> String {
    let p = status.progress;
    if p.tip == 0 {
        return "No block yet".into();
    }

    match status.caught_up() {
        true => amount::group(p.tip),
        false => format!("{} of {}", amount::group(p.scanned.saturating_sub(1)), amount::group(p.tip)),
    }
}

fn network_block(ui: &Ui, cx: &Ctx, rect: Rect, status: &Status) -> bool {
    let th = cx.th;
    let live = status.live();
    let resp = widgets::click(ui, rect, "network");
    widgets::speak(&resp, egui::Role::Button, true, &format!("Connection: {}. Open network settings", live_text(&live)), None);
    if resp.hovered() {
        ui.painter().rect_filled(rect, 0.0, th.pick.gamma_multiply(0.5));
    }

    widgets::hline(ui, rect.left(), rect.right(), rect.top(), th.line);
    let (x, right, y) = (rect.left() + 34.0, rect.right() - 16.0, rect.top() + 20.0);
    widgets::dot(ui, pos2(rect.left() + 22.0, y), pick(live == Live::Synced, th.good, pick(matches!(live, Live::Trouble(..)), th.bad, th.accent)));
    widgets::left(ui, x, y, &live_text(&live), (SMALL, Face::Medium, th.text));
    icons::draw(ui.painter(), pos2(right - 6.0, y), 14.0, "chevron-right", th.dim);
    let time = cx.net.latency().filter(|_| live == Live::Synced).map(|ms| format!("{ms} ms")).unwrap_or_default();
    widgets::right(ui, right, y + 19.0, &time, (TINY, Face::Mono, th.soft));
    widgets::fit(ui, pos2(x, y + 19.0), Align2::LEFT_CENTER, &pick(matches!(live, Live::Syncing(_)), format!("Block {}", amount::group(status.progress.scanned.saturating_sub(1))), height_text(status)), (TINY, Face::Mono, th.soft), right - x - 52.0);
    if let Live::Syncing(part) = live {
        widgets::progress(ui, &th, Rect::from_min_size(rect.min, vec2(rect.width(), 2.0)), part);
    }

    let tip = match &live {
        Live::Trouble(_, why) => why.clone(),
        Live::Syncing(_) => format!("{}, {:.1} blocks a second", height_text(status), status.progress.blocks_per_sec),
        _ => "Node and network settings".into(),
    };

    resp.on_hover_text(tip).clicked()
}

pub fn shown(cx: &Ctx, text: &str) -> String {
    pick(cx.hidden(), DOTS.to_string(), text.to_string())
}

pub fn digits(value: u64) -> String {
    let full = amount::format_short(value, 12);
    let keep = full.trim_end_matches('0').len().max(full.len() - 8);

    full[..keep].to_string()
}

fn address_name(index: u32, rows: &[AddrRow]) -> String {
    rows.iter().find(|r| r.index == index).map(|r| r.name()).unwrap_or_else(|| format!("Subaddress {index}"))
}

pub fn entry_name(entry: &Entry, rows: &[AddrRow]) -> String {
    let name_of = |index: u32| address_name(index, rows);
    match (entry.failed, entry.outgoing, own_target(entry, rows)) {
        (true, _, _) => "Failed payment".into(),
        (_, true, Some(index)) => format!("Moved to {}", name_of(index)),
        (_, true, None) => "Sent".into(),
        _ if entry.coinbase => "Mining reward".into(),
        _ => name_of(entry.indexes.first().copied().unwrap_or(0)),
    }
}

pub fn own_target(entry: &Entry, rows: &[AddrRow]) -> Option<u32> {
    if !entry.outgoing || entry.to.is_empty() {
        return None;
    }

    let mut index = None;
    for (addr, _) in &entry.to {
        let row = rows.iter().find(|r| r.address == *addr)?;
        index = Some(row.index);
    }

    index
}

#[cfg(test)]
mod tests {
    use hollow_core::state::{Own, Owned, Sent, TxInfo};

    use super::*;

    #[test]
    fn digits_never_drop_atomic_units() {
        assert_eq!(digits(12_783_700_000_000), "12.7837");
        assert_eq!(digits(1), "0.000000000001");
        assert_eq!(digits(1_500_000_000_000), "1.5000");
        assert_eq!(digits(2_500_000_000_000_000), "2,500.0000");
    }

    #[test]
    fn money_moved_to_oneself_is_listed_until_it_unlocks() {
        let send = hex::encode([9u8; 32]);
        let coin = Owned { blob: String::new(), tx: [7; 32], key: [1; 32], key_image: None, height: 100, amount: 5_000, account: 0, index: 0, unlock_height: 110, spent: None, spent_height: None, pending: Some([9; 32]), frozen: false };
        let own = vec![Own { account: 0, index: 1, amount: 2_000 }, Own { account: 1, index: 0, amount: 1_000 }];
        let sent = Sent { amount: 3_000, change: 1_900, own, ..Default::default() };
        let mut state = WalletState::new(1);
        state.tip = 500;
        state.outputs.push(coin);
        state.txs.insert(send.clone(), TxInfo { fee: 100, sent: Some(sent), ..Default::default() });
        let rows = [AddrRow { index: 1, label: "Savings".into(), address: String::new(), received: 0, used: false }];
        let listed = |state: &WalletState, account: u32| -> Vec<(String, u64, u64)> { maturing(state, account, &state.history(account), &rows).into_iter().map(|m| (m.name, m.amount, m.done)).collect() };
        let locked = |state: &WalletState, account: u32| state.balance(account).total - state.balance(account).unlocked;

        assert_eq!(listed(&state, 0), [("Change from a payment".into(), 1_900, 0), ("Savings".into(), 2_000, 0)]);
        assert_eq!(listed(&state, 1), [("Subaddress 0".into(), 1_000, 0)]);
        assert_eq!([locked(&state, 0), locked(&state, 1)], [3_900, 1_000]);

        // The block brings all three coins.
        let spent = Owned { pending: None, spent: Some([9; 32]), spent_height: Some(501), ..state.outputs[0].clone() };
        state.outputs = vec![spent.clone()];
        for (key, account, index, amount) in [(2, 0, 0, 1_900), (3, 0, 1, 2_000), (4, 1, 0, 1_000)] {
            state.outputs.push(Owned { tx: [9; 32], key: [key; 32], height: 501, unlock_height: 511, spent: None, spent_height: None, account, index, amount, ..spent.clone() });
        }
        state.txs.get_mut(&send).unwrap().height = Some(501);
        state.tip = 503;
        assert_eq!(listed(&state, 0), [("Change from a payment".into(), 1_900, 3), ("Savings".into(), 2_000, 3)]);
        assert_eq!(listed(&state, 1), [("Subaddress 0".into(), 1_000, 3)]);
        assert_eq!([locked(&state, 0), locked(&state, 1)], [3_900, 1_000]);

        state.tip = 510;
        assert!(listed(&state, 0).is_empty() && listed(&state, 1).is_empty());
        assert_eq!([locked(&state, 0), locked(&state, 1)], [0, 0]);
    }
}
