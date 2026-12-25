use egui::{Align2, Rect, Ui, pos2, vec2};
use hollow_core::send::{Draft, Prepared, Priority, TransferError};
use hollow_core::state::{Hash, WalletState};
use hollow_core::{MoneroAddress, Network, amount, keys, uri};
use zeroize::Zeroizing;

use crate::app::{Action, Ctx};
use crate::home::capital;
use crate::icons;
use crate::overview::local;
use crate::session::{Cmd, Reply, Session, Status};
use crate::theme::{BODY, Face, SMALL, pick};
use crate::wallet::{Sub, WalletPage, digits};
use crate::widgets::{self, Button, DOTS, Field, Kind, Tone};

const RAIL: f32 = 380.0;
const SHORT: f32 = 470.0;
const PROMISE: &str = "Hollow picks decoys and works out the exact fee next. Nothing is sent until you confirm.";
const HANDING: &str = "Signing and handing the transaction to the node.";
const CHECK: &str = "Check every group against the address the recipient gave you. A Monero payment can't be undone.";
const VAGUE: &str = "Couldn't build the transaction. Show your balance to see the details.";
const TIGHT: &str = "There isn't enough unlocked money in this account for that amount and its fee.";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Form,
    Building,
    Review,
    Sending,
    Done,
}

#[derive(Clone)]
pub struct Quote {
    pub to: String,
    pub amount: u64,
    pub fee: u64,
    pub all: bool,
}

pub struct SendFlow {
    step: Step,
    account: u32,
    network: Network,
    address: String,
    amount: String,
    sweep: bool,
    priority: Priority,
    password: String,
    prepared: Option<Box<Prepared>>,
    quote: Option<Quote>,
    error: Option<Trouble>,
    reveal: bool,
    txid: Option<Hash>,
}

struct Trouble {
    text: String,
    masked: Option<&'static str>,
}

impl Trouble {
    fn text(&self, cx: &Ctx) -> &str {
        self.masked.filter(|_| cx.hidden()).unwrap_or(&self.text)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Press {
    Send,
    Back,
    Cancel,
}

struct Seat<'a> {
    from: &'a str,
    account: &'a str,
    available: u64,
    locked: u64,
    ready: bool,
}

impl SendFlow {
    pub fn new(account: u32, network: &str) -> SendFlow {
        SendFlow {
            step: Step::Form,
            account,
            network: keys::network_from(network),
            address: String::new(),
            amount: String::new(),
            sweep: false,
            priority: Priority::Normal,
            password: String::new(),
            prepared: None,
            quote: None,
            error: None,
            reveal: false,
            txid: None,
        }
    }

    #[cfg(feature = "demo")]
    pub fn fill(&mut self, address: &str, amount: &str, fee: Option<u64>) {
        self.address = address.into();
        self.amount = amount.into();
        let Some(fee) = fee else { return };
        self.quote = Some(Quote { to: address.into(), amount: amount::parse(amount).unwrap_or(0), fee, all: false });
        self.step = Step::Review;
    }

    #[cfg(feature = "demo")]
    pub fn fill_all(&mut self, address: &str, amount: &str, fee: u64) {
        self.fill(address, amount, Some(fee));
        self.sweep = true;
        self.quote = self.quote.take().map(|q| Quote { all: true, ..q });
    }

    #[cfg(all(test, feature = "demo"))]
    pub fn typed(&mut self) -> &mut String {
        &mut self.password
    }

    #[cfg(all(test, feature = "demo"))]
    pub fn jump(&mut self, step: Step) {
        self.step = step;
        self.txid = Some([7; 32]);
    }

    pub fn reply(&mut self, reply: Reply) {
        match reply {
            Reply::Prepared(Ok(prepared)) => {
                let to = prepared.to.first().map(|(a, _)| a.clone()).unwrap_or_default();
                self.quote = Some(Quote { to, amount: prepared.amount, fee: prepared.fee, all: self.sweep });
                self.reveal = false;
                self.prepared = Some(prepared);
                self.step = Step::Review;
            }
            Reply::Prepared(Err(err)) => {
                self.error = Some(trouble(&err));
                self.step = Step::Form;
            }
            Reply::Submitted(Ok(hash)) => {
                self.txid = Some(hash);
                self.prepared = None;
                self.step = Step::Done;
            }
            Reply::Submitted(Err(err)) => {
                self.error = Some(Trouble { text: err, masked: None });
                self.step = Step::Review;
            }
        }
    }

    fn masked(&self, cx: &Ctx, quote: &Quote) -> bool {
        quote.all && cx.hidden() && !self.reveal
    }

    fn money(&self, cx: &Ctx, quote: &Quote, value: u64) -> String {
        pick(self.masked(cx, quote), DOTS.to_string(), digits(value))
    }

    pub fn reviewing(&self) -> bool {
        matches!(self.step, Step::Review | Step::Sending)
    }

    fn parsed(&self) -> Result<MoneroAddress, String> {
        keys::parse_address(self.network, &self.address).map_err(|_| {
            let other = [Network::Mainnet, Network::Stagenet, Network::Testnet]
                .into_iter()
                .find(|n| *n != self.network && keys::parse_address(*n, &self.address).is_ok());
            match other {
                Some(net) => format!("That's a {} address. This wallet is on {}.", keys::network_name(net), keys::network_name(self.network)),
                None => "That isn't a valid Monero address.".to_string(),
            }
        })
    }

    fn draft(&self) -> Option<Draft> {
        let address = self.parsed().ok()?;
        let value = match self.sweep {
            true => 0,
            false => amount::parse(&self.amount).filter(|a| *a > 0)?,
        };

        Some(Draft { to: vec![(address, value)], sweep: self.sweep, priority: self.priority, account: self.account })
    }

    fn step_row(&self, ui: &Ui, cx: &Ctx, rect: Rect) {
        let th = cx.th;
        let on = match self.step {
            Step::Form | Step::Building => 0,
            Step::Review | Step::Sending => 1,
            Step::Done => 2,
        };
        let names = ["Details", "Review", "Sent"];
        let total: f32 = names.iter().map(|n| widgets::width(ui, n, SMALL, Face::Medium)).sum::<f32>() + 60.0;
        let mut x = rect.right() - total;
        for (idx, name) in names.into_iter().enumerate() {
            let y = rect.center().y;
            let end = widgets::left(ui, x, y, name, (SMALL, Face::Medium, pick(idx == on, th.text, th.dim))).right();
            if idx == on {
                widgets::hline(ui, x, end, y + 12.0, th.solid);
            }

            if idx < 2 {
                icons::draw(ui.painter(), pos2(end + 15.0, y), 12.0, "chevron-right", th.dim);
            }

            x = end + 30.0;
        }
    }

    fn form(&mut self, ui: &mut Ui, cx: &Ctx, seat: &Seat) {
        let th = cx.th;
        ui.add_space(18.0);
        self.recipient(ui, cx);
        ui.add_space(24.0);
        self.amount_field(ui, cx, seat.available);
        ui.add_space(24.0);
        widgets::label(ui, &th, "Priority");
        let options: Vec<(Priority, &str)> = Priority::ALL.iter().map(|p| (*p, p.label())).collect();
        let rect = widgets::row(ui, 36.0);
        widgets::segments(ui, &th, rect, &options, &mut self.priority);
        ui.add_space(8.0);
        widgets::para(ui, "Higher priority pays a larger fee to be picked up sooner when the network is busy.", SMALL, th.soft);
    }

    fn recipient(&mut self, ui: &mut Ui, cx: &Ctx) {
        let th = cx.th;
        let head = widgets::label(ui, &th, "Recipient");
        let paste = widgets::link(ui, &th, pos2(head.right(), head.top() + 10.0), Align2::RIGHT_CENTER, "Paste").clicked();
        let before = self.address.clone();
        let bad = !self.address.trim().is_empty() && self.parsed().is_err();
        if paste {
            self.address.clear();
        }

        let resp = Field::new(&mut self.address).hint("Monero address or monero: link").mono(BODY).rows(3).error(bad).fill(ui, &th, 78.0);
        if paste {
            resp.request_focus();
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste);
        }

        if self.address != before && self.address.trim_start().to_lowercase().starts_with("monero:") {
            let req = uri::parse(&self.address);
            self.address = req.address;
            if let Some(a) = req.amount {
                self.amount = amount::format(a).replace(',', "");
                self.sweep = false;
            }
        }

        ui.add_space(8.0);
        let (icon, ink, msg) = match (self.address.trim().is_empty(), self.parsed()) {
            (true, _) => ("check", th.dim, "Hollow checks the address as you type.".to_string()),
            (_, Ok(addr)) => ("check", th.good, self.kind(&addr)),
            (_, Err(err)) => ("triangle-alert", th.bad, err),
        };
        widgets::note(ui, icon, ink, &msg, pick(ink == th.bad, th.bad, th.soft));
    }

    fn kind(&self, addr: &MoneroAddress) -> String {
        let kind = match (addr.is_subaddress(), addr.payment_id().is_some()) {
            (true, _) => "Subaddress",
            (false, true) => "Integrated address with a payment ID",
            (false, false) => "Standard address",
        };

        format!("{kind} on {}", capital(keys::network_name(self.network)))
    }

    fn amount_field(&mut self, ui: &mut Ui, cx: &Ctx, available: u64) {
        let th = cx.th;
        let head = widgets::label(ui, &th, "Amount");
        let toggle = pick(self.sweep, "Enter an amount", "Send all");
        if widgets::link(ui, &th, pos2(head.right(), head.top() + 10.0), Align2::RIGHT_CENTER, toggle).clicked() {
            self.sweep = !self.sweep;
        }

        if self.sweep {
            let rect = widgets::row(ui, 58.0);
            ui.painter().rect(rect, widgets::RADIUS, th.nav, egui::Stroke::new(1.0, th.rim), egui::StrokeKind::Inside);
            widgets::left(ui, rect.left() + 16.0, rect.center().y, "Everything available, minus the network fee", (BODY, Face::Medium, th.text));
            return;
        }

        let parsed = amount::parse(&self.amount);
        let bad = !self.amount.trim().is_empty() && parsed.is_none_or(|a| a == 0);
        let over = parsed.is_some_and(|a| a > available);
        Field::new(&mut self.amount).hint("0.00").mono(24.0).suffix("XMR").error(bad || over).fill(ui, &th, 58.0);
        ui.add_space(8.0);
        let msg = match (bad, over, cx.hidden()) {
            (true, _, _) if self.amount.contains(',') => "Use a point for decimals and no commas, like 1234.5.".to_string(),
            (true, _, _) => "Enter a number, up to 12 decimal places.".to_string(),
            (_, true, true) => "That's more than you have available.".to_string(),
            (_, true, false) => format!("You have {} XMR available.", digits(available)),
            (_, _, true) => "Available balance is hidden.".to_string(),
            _ => format!("{} available", digits(available)),
        };
        widgets::para(ui, &msg, SMALL, pick(bad || over, th.bad, th.soft));
    }

    fn form_rail(&mut self, ui: &mut Ui, cx: &Ctx, seat: &Seat, session: &Session) {
        let th = cx.th;
        let wanted = amount::parse(&self.amount).filter(|a| *a > 0 && !self.sweep);
        let sum = pick(self.sweep, "Everything available".to_string(), wanted.map(digits).unwrap_or_else(|| "\u{2014}".into()));
        let rest = wanted.and_then(|a| seat.available.checked_sub(a)).filter(|_| !cx.hidden()).map(digits);
        widgets::line(ui, 34.0, "This payment", (BODY, Face::Medium, th.text));
        ui.add_space(8.0);
        widgets::fact(ui, &th, "From", seat.from, Face::Regular);
        widgets::fact(ui, &th, "Amount", &sum, pick(self.sweep, Face::Regular, Face::Mono));
        widgets::fact(ui, &th, "Network fee", "At review", Face::Regular);
        if let Some(rest) = rest {
            widgets::fact(ui, &th, "Left before the fee", &rest, Face::Mono);
        }

        ui.add_space(14.0);
        let rect = widgets::row(ui, 40.0);
        self.review_button(ui, cx, rect, seat, session);
        ui.add_space(14.0);
        widgets::para(ui, PROMISE, SMALL, th.soft);
    }

    fn review_button(&mut self, ui: &Ui, cx: &Ctx, rect: Rect, seat: &Seat, session: &Session) {
        let draft = self.draft().filter(|_| seat.ready);
        let go = Button::new("Review payment", Kind::Main).enabled(draft.is_some()).at(ui, &cx.th, rect).clicked();
        if let Some(draft) = draft.filter(|_| go) {
            self.error = None;
            self.step = Step::Building;
            session.send(Cmd::Prepare(draft));
        }
    }

    fn form_foot(&mut self, ui: &mut Ui, cx: &Ctx, seat: &Seat, session: &Session) {
        let th = cx.th;
        let rect = widgets::row(ui, 64.0);
        let spot = Rect::from_min_size(pos2(rect.right() - 160.0, rect.top() + 12.0), vec2(160.0, 40.0));
        let typed = amount::parse(&self.amount).filter(|a| *a > 0).map(|a| format!("{} XMR", digits(a)));
        let sum = pick(self.sweep, "Everything available".to_string(), typed.unwrap_or_else(|| "No amount yet".into()));
        let room = rect.width() - 180.0;
        widgets::fit(ui, pos2(rect.left(), rect.top() + 22.0), Align2::LEFT_CENTER, &sum, (BODY, Face::Medium, th.text), room);
        widgets::fit(ui, pos2(rect.left(), rect.top() + 42.0), Align2::LEFT_CENTER, &format!("From {}, fee at review", seat.from), (SMALL, Face::Regular, th.soft), room);
        self.review_button(ui, cx, spot, seat, session);
    }

    fn review(&mut self, ui: &mut Ui, cx: &Ctx, quote: &Quote, earlier: Option<(usize, u64)>, seat: &Seat, pinned: bool) {
        let th = cx.th;
        ui.add_space(16.0);
        let lead = pick(quote.all, format!("You are sending everything available in {}", seat.account), "The recipient gets".to_string());
        widgets::para(ui, &lead, BODY, pick(quote.all, th.text, th.soft));
        let rect = widgets::row(ui, 48.0);
        let end = widgets::left(ui, rect.left(), rect.center().y, &self.money(cx, quote, quote.amount), (34.0, Face::MonoMedium, th.text)).right();
        let end = widgets::left(ui, end + 10.0, rect.center().y + 6.0, "XMR", (BODY, Face::Mono, th.soft)).right();
        if self.masked(cx, quote) && widgets::link(ui, &th, pos2(end + 18.0, rect.center().y + 6.0), Align2::LEFT_CENTER, "Show amount").clicked() {
            self.reveal = true;
        }

        if quote.all {
            let left = match seat.locked {
                0 => String::new(),
                locked => format!(" {} XMR that is still locked stays in {}.", pick(cx.hidden(), DOTS.to_string(), digits(locked)), seat.account),
            };
            widgets::para(ui, &format!("This is what the recipient gets, after the network fee.{left}"), SMALL, th.soft);
        }

        ui.add_space(18.0);
        let head = widgets::line(ui, 28.0, "To this address", (BODY, Face::Regular, th.soft));
        let kind = keys::parse_address(self.network, &quote.to).map(|a| self.kind(&a)).unwrap_or_default();
        widgets::right(ui, ui.max_rect().right(), head.center().y, &kind, (SMALL, Face::Regular, th.soft));
        let frame = egui::Frame::new().fill(th.nav).stroke(egui::Stroke::new(1.0, th.line)).corner_radius(widgets::RADIUS);
        frame.inner_margin(egui::Margin::symmetric(28, 24)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let size = pick(ui.available_width() < 520.0, 17.0, 21.0);
            widgets::address(ui, &th, &quote.to, size);
        });
        if !pinned {
            ui.add_space(14.0);
            widgets::note(ui, "triangle-alert", th.accent, CHECK, th.text);
        }

        ui.add_space(24.0);
        widgets::para(ui, "Earlier payments to this address", BODY, th.soft);
        let known = match earlier {
            None => "None recorded in this wallet.".to_string(),
            Some((1, last)) => format!("One, on {}.", local(last).format("%-d %b %Y")),
            Some((count, last)) => format!("{count}, the last on {}.", local(last).format("%-d %b %Y")),
        };
        widgets::para(ui, &known, BODY, th.text);
    }

    fn review_rail(&mut self, ui: &mut Ui, cx: &Ctx, seat: &Seat, session: &Session, quote: &Quote) -> bool {
        let th = cx.th;
        let sending = self.step == Step::Sending;
        widgets::line(ui, 34.0, "Payment", (BODY, Face::Medium, th.text));
        ui.add_space(8.0);
        widgets::fact(ui, &th, "Recipient gets", &self.money(cx, quote, quote.amount), Face::Mono);
        widgets::fact(ui, &th, "Network fee", &self.money(cx, quote, quote.fee), Face::Mono);
        ui.add_space(6.0);
        widgets::rule(ui, &th);
        ui.add_space(6.0);
        widgets::fact(ui, &th, &format!("Taken from {}", seat.account), &self.money(cx, quote, quote.amount + quote.fee), Face::MonoMedium);
        widgets::fact(ui, &th, "From", seat.from, Face::Regular);
        ui.add_space(20.0);
        widgets::label(ui, &th, "Wallet password");
        let rect = widgets::row(ui, 38.0);
        self.password_field(ui, cx, rect, "");
        if self.password.is_empty() && !sending {
            ui.add_space(8.0);
            widgets::para(ui, "Nothing leaves the wallet until you type its password and confirm.", SMALL, th.soft);
        }
        if let Some(err) = &self.error {
            ui.add_space(8.0);
            widgets::note(ui, "triangle-alert", th.bad, err.text(cx), th.bad);
        }

        ui.add_space(16.0);
        if sending {
            waiting(ui, cx, "Sending", HANDING);
            return true;
        }

        let label = pick(self.masked(cx, quote), "Send everything".to_string(), format!("Send {} XMR", digits(quote.amount)));
        let send = Button::new(&label, Kind::Main).enabled(!self.password.is_empty()).fill(ui, &th, 42.0).clicked();
        ui.add_space(8.0);
        let back = Button::new("Back to details", Kind::Plain).fill(ui, &th, 38.0).clicked();
        ui.add_space(4.0);
        let cancel = Button::new("Cancel payment", Kind::Bare).fill(ui, &th, 38.0).clicked();

        self.press([(send, Press::Send), (back, Press::Back), (cancel, Press::Cancel)], session)
    }

    fn password_field(&mut self, ui: &mut Ui, cx: &Ctx, rect: Rect, hint: &str) {
        let sending = self.step == Step::Sending;
        let bad = self.error.is_some();
        let resp = ui.add_enabled_ui(!sending, |ui| Field::new(&mut self.password).hint(hint).password().error(bad).at(ui, &cx.th, rect)).inner;
        if !sending && self.password.is_empty() {
            widgets::focus_if_idle(ui, &resp);
        }
    }

    fn press(&mut self, buttons: [(bool, Press); 3], session: &Session) -> bool {
        let Some((_, press)) = buttons.into_iter().find(|(hit, _)| *hit) else { return true };
        match press {
            Press::Send if !self.password.is_empty() => self.submit(session),
            Press::Back => {
                self.step = Step::Form;
                self.password.clear();
                self.error = None;
            }
            _ => {}
        }

        press != Press::Cancel
    }

    fn foot_height(&self, ui: &Ui, cx: &Ctx, width: f32) -> f32 {
        if self.step == Step::Form {
            return 64.0;
        }

        let extra = self.error.as_ref().map(|e| widgets::note_height(ui, e.text(cx), width) + 8.0);
        let check = widgets::note_height(ui, CHECK, width) + 10.0;

        112.0 + check + extra.unwrap_or(0.0)
    }

    fn review_foot(&mut self, ui: &mut Ui, cx: &Ctx, seat: &Seat, session: &Session, quote: &Quote) -> bool {
        let th = cx.th;
        ui.add_space(12.0);
        widgets::note(ui, "triangle-alert", th.accent, CHECK, th.text);
        ui.add_space(6.0);
        let rect = widgets::row(ui, 32.0);
        let y = rect.center().y;
        let sending = self.step == Step::Sending;
        let total = match quote.all {
            true => format!("Everything available, {} XMR", self.money(cx, quote, quote.amount + quote.fee)),
            false => format!("Total {} XMR", self.money(cx, quote, quote.amount + quote.fee)),
        };
        let end = widgets::left(ui, rect.left(), y, &total, (BODY, Face::Medium, th.text)).right() + 12.0;
        let more = format!("from {}, fee {}", seat.from, self.money(cx, quote, quote.fee));
        widgets::fit(ui, pos2(end, y), Align2::LEFT_CENTER, &more, (SMALL, Face::Regular, th.soft), rect.right() - end);
        if let Some(err) = &self.error {
            widgets::note(ui, "triangle-alert", th.bad, err.text(cx), th.bad);
            ui.add_space(8.0);
        }

        ui.add_space(4.0);
        if sending {
            waiting(ui, cx, "Sending", HANDING);
            return true;
        }

        let rect = widgets::row(ui, 40.0);
        let spot = |back: f32, wide: f32| Rect::from_min_size(pos2(rect.right() - back, rect.top()), vec2(wide, 40.0));
        self.password_field(ui, cx, Rect::from_min_max(rect.min, pos2(rect.right() - 306.0, rect.bottom())), "Wallet password");
        let send = Button::new("Send payment", Kind::Main).enabled(!self.password.is_empty()).at(ui, &th, spot(296.0, 132.0)).clicked();
        let back = Button::new("Back", Kind::Plain).at(ui, &th, spot(156.0, 70.0)).clicked();
        let cancel = Button::new("Cancel", Kind::Bare).at(ui, &th, spot(78.0, 78.0)).clicked();

        self.press([(send, Press::Send), (back, Press::Back), (cancel, Press::Cancel)], session)
    }

    fn submit(&mut self, session: &Session) {
        let Some(prepared) = self.prepared.clone() else { return };
        let password = Zeroizing::new(std::mem::take(&mut self.password));
        self.error = None;
        self.step = Step::Sending;
        session.send(Cmd::Submit(prepared, password));
    }

    fn done(&mut self, ui: &mut Ui, cx: &Ctx) -> (bool, bool) {
        let th = cx.th;
        let hash = self.txid.map(hex::encode).unwrap_or_default();
        ui.add_space(26.0);
        let rect = widgets::row(ui, 34.0);
        icons::draw(ui.painter(), pos2(rect.left() + 11.0, rect.center().y), 22.0, "check", th.good);
        let sum = self.quote.as_ref().filter(|_| !cx.hidden()).map(|q| format!("{} XMR sent", digits(q.amount))).unwrap_or_else(|| "Payment sent".into());
        widgets::left(ui, rect.left() + 34.0, rect.center().y, &sum, (20.0, Face::Bold, th.text));
        ui.add_space(8.0);
        widgets::para(ui, "The node accepted it. It shows up as pending until the next block, usually within two minutes.", BODY, th.soft);
        ui.add_space(20.0);
        widgets::copy_block(ui, &th, "Transaction ID", &hash);
        ui.add_space(12.0);

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let done = Button::new("Done", Kind::Main).show(ui, &th, 38.0).clicked();
            let look = Button::new("View in history", Kind::Plain).show(ui, &th, 38.0).clicked();

            (done, look)
        })
        .inner
    }
}

impl WalletPage {
    pub fn send_page(&mut self, ui: &mut Ui, cx: &Ctx, rect: Rect, status: &Status) -> Option<Action> {
        let th = cx.th;
        if !self.cache.can_spend {
            widgets::pane(ui, rect, "send", vec2(32.0, 18.0), |ui| {
                widgets::title(ui, &th, "Send");
                ui.add_space(14.0);
                widgets::narrow(ui, 560.0, |ui| widgets::notice(ui, &th, Tone::Warn, "This is a view-only wallet, so it can't send."));
            });
            return None;
        }

        let account = self.cache.accounts.get(self.account as usize).map(|a| a.label.clone()).unwrap_or_default();
        let from = format!("{} \u{b7} {account}", self.name);
        let balance = self.cache.balance;
        let seat = Seat { from: &from, account: &account, available: balance.unlocked, locked: balance.total.saturating_sub(balance.unlocked), ready: status.caught_up() };
        let (main, side) = match rect.height() < SHORT {
            true => (rect, None),
            false => widgets::rail(ui, &th, rect, RAIL, 480.0),
        };
        let pinned = side.is_none() && (self.send.step == Step::Form || self.send.reviewing());
        let mut keep = true;
        let mut body = main;
        if pinned {
            let tall = self.send.foot_height(ui, cx, main.width() - 64.0);
            body = widgets::footer(ui, &th, main, tall, 32.0, |ui| keep &= self.send_foot(ui, cx, &seat));
        }

        let mut seen = false;
        widgets::pane(ui, body, "send", vec2(32.0, 18.0), |ui| {
            widgets::narrow(ui, 640.0, |ui| {
                let head = widgets::title(ui, &th, pick(self.send.reviewing(), "Review payment", "Send"));
                self.send.step_row(ui, cx, head);
                let (stay, look) = self.send_body(ui, cx, &seat, pinned);
                keep &= stay;
                seen = look;
                if pinned && !self.send.reviewing() {
                    ui.add_space(18.0);
                    widgets::para(ui, PROMISE, SMALL, th.soft);
                }
            });
        });
        if let Some(side) = side {
            widgets::pane(ui, side, "payment", vec2(28.0, 18.0), |ui| keep &= self.send_rail(ui, cx, &seat));
        }

        if seen {
            let hash = self.send.txid;
            self.history.open(hash);
            self.sub = Sub::History;
        }

        if !keep {
            self.send = SendFlow::new(self.account, &self.network);
            self.cache.loaded = false;
        }

        None
    }

    fn send_body(&mut self, ui: &mut Ui, cx: &Ctx, seat: &Seat, pinned: bool) -> (bool, bool) {
        match (self.send.step, self.send.quote.clone()) {
            (Step::Form, _) => {
                if !seat.ready {
                    ui.add_space(14.0);
                    widgets::notice(ui, &cx.th, Tone::Warn, "You can send once the wallet has caught up with the network.");
                }

                if let Some(err) = &self.send.error {
                    ui.add_space(14.0);
                    widgets::notice(ui, &cx.th, Tone::Bad, err.text(cx));
                }

                self.send.form(ui, cx, seat);
            }
            (Step::Building, _) => {
                ui.add_space(26.0);
                waiting(ui, cx, "Building the transaction", "Picking decoys from the chain to hide which coins are yours. This takes a few seconds.");
            }
            (Step::Review | Step::Sending, Some(quote)) => {
                let earlier = self.paid_before(&quote.to);
                self.send.review(ui, cx, &quote, earlier, seat, pinned);
            }
            (Step::Review | Step::Sending, None) => self.send.step = Step::Form,
            (Step::Done, _) => {
                let (done, seen) = self.send.done(ui, cx);

                return (!done && !seen, seen);
            }
        }

        (true, false)
    }

    fn send_rail(&mut self, ui: &mut Ui, cx: &Ctx, seat: &Seat) -> bool {
        let Some(session) = &self.session else { return true };
        match (self.send.step, self.send.quote.clone()) {
            (Step::Form, _) => self.send.form_rail(ui, cx, seat, session),
            (Step::Review | Step::Sending, Some(quote)) => return self.send.review_rail(ui, cx, seat, session, &quote),
            _ => {}
        }

        true
    }

    fn send_foot(&mut self, ui: &mut Ui, cx: &Ctx, seat: &Seat) -> bool {
        let Some(session) = &self.session else { return true };
        let Some(quote) = self.send.quote.clone().filter(|_| self.send.reviewing()) else {
            self.send.form_foot(ui, cx, seat, session);
            return true;
        };

        self.send.review_foot(ui, cx, seat, session, &quote)
    }

    fn paid_before(&self, address: &str) -> Option<(usize, u64)> {
        let guard = self.session.as_ref()?.wallet.try_lock().ok()?;

        payments_to(&guard.state, address)
    }
}

fn trouble(err: &TransferError) -> Trouble {
    let text = err.to_string();
    if matches!(err, TransferError::Build(_)) && text.contains("not enough funds") {
        return Trouble { text: TIGHT.into(), masked: None };
    }

    let masked = match err {
        TransferError::Funds { .. } => Some(TIGHT),
        TransferError::Build(_) => Some(VAGUE),
        _ => None,
    };

    Trouble { text, masked }
}

fn payments_to(state: &WalletState, address: &str) -> Option<(usize, u64)> {
    let hits = state.txs.values().filter(|t| !t.failed && t.sent.as_ref().is_some_and(|s| s.to.iter().any(|(to, _)| to == address)));
    let times: Vec<u64> = hits.map(|t| t.timestamp).collect();

    times.iter().max().map(|last| (times.len(), *last))
}

fn waiting(ui: &mut Ui, cx: &Ctx, title: &str, msg: &str) {
    let th = cx.th;
    let rect = widgets::row(ui, 28.0);
    widgets::spinner(ui, &th, pos2(rect.left() + 9.0, rect.center().y), 7.0);
    widgets::left(ui, rect.left() + 30.0, rect.center().y, title, (BODY, Face::Medium, th.text));
    ui.add_space(4.0);
    widgets::para(ui, msg, SMALL, th.soft);
}
