use egui::{Align2, Rect, Ui, pos2, vec2};
use hollow_core::{amount, uri};

use crate::app::{Action, Ctx};
use crate::theme::{BODY, Face, SMALL, TINY, pick, rgb};
use crate::wallet::{AddrRow, WalletPage, digits, shown};
use crate::widgets::{self, Button, Field, Kind};

#[derive(Default)]
pub struct Receive {
    pub index: Option<u32>,
    request: bool,
    amount: String,
    label: String,
    label_for: Option<u32>,
    fresh: Option<u32>,
    qr: Option<(String, egui::TextureHandle)>,
}

impl WalletPage {
    fn receive_index(&mut self) -> u32 {
        if let Some(index) = self.receive.index {
            return index;
        }

        let index = self.session.as_ref().map(|s| s.wallet.lock().expect("wallet lock").unused_address(self.account)).unwrap_or(0);
        self.receive.index = Some(index);
        self.cache.loaded = false;

        index
    }

    fn new_address(&mut self) {
        let Some(session) = &self.session else { return };
        let index = session.wallet.lock().expect("wallet lock").new_address(self.account, "");
        self.cache.loaded = false;
        self.receive = Receive { index: Some(index), fresh: Some(index), ..Default::default() };
        self.say(&format!("New address {index} is ready"));
    }

    fn save_label(&mut self, index: u32, label: &str) {
        let Some(session) = &self.session else { return };
        let mut guard = session.wallet.lock().expect("wallet lock");
        guard.state.mark_used(self.account, index);
        let slot = &mut guard.state.accounts[self.account as usize].labels[index as usize];
        if *slot == label.trim() {
            return;
        }

        *slot = label.trim().to_string();
        let _ = guard.save();
        self.cache.loaded = false;
    }

    pub fn receive_page(&mut self, ui: &mut Ui, cx: &Ctx, rect: Rect) -> Option<Action> {
        let index = self.receive_index();
        let at = self.cache.addresses.iter().position(|a| a.index == index)?;
        if self.receive.label_for != Some(index) {
            self.receive.label = self.cache.addresses[at].label.clone();
            self.receive.label_for = Some(index);
        }

        widgets::pane(ui, rect, "receive", vec2(32.0, 18.0), |ui| {
            let th = cx.th;
            let head = widgets::title(ui, &th, "Receive");
            let spot = Rect::from_min_size(pos2(head.right() - 284.0, head.top()), vec2(284.0, 32.0));
            if widgets::segments(ui, &th, spot, &[(false, "Address"), (true, "Payment request")], &mut self.receive.request) {
                self.receive.amount.clear();
            }

            ui.add_space(24.0);
            self.offer(ui, cx, index, at);
            ui.add_space(32.0);
            let rule = widgets::row(ui, 1.0);
            widgets::hline(ui, rule.left() - 32.0, rule.right() + 32.0, rule.top().round(), th.line);
            self.address_list(ui, cx, index);
        });

        None
    }

    fn offer(&mut self, ui: &mut Ui, cx: &Ctx, index: u32, at: usize) {
        let address = self.cache.addresses[at].address.clone();
        let link = uri::build(&address, amount::parse(&self.receive.amount));
        ui.horizontal_top(|ui| {
            self.qr_box(ui, &link);
            ui.add_space(32.0);
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                self.offer_text(ui, cx, index, at, &address, &link);
            });
        });
    }

    fn offer_text(&mut self, ui: &mut Ui, cx: &Ctx, index: u32, at: usize, address: &str, link: &str) {
        let th = cx.th;
        let row = &self.cache.addresses[at];
        let head = widgets::row(ui, 26.0);
        let (icon, note, ink) = match (row.used, index, self.receive.fresh == Some(index)) {
            (true, _, _) => ("history", "Used before", th.soft),
            (false, 0, _) => ("", "Primary address", th.soft),
            (false, _, true) => ("plus", "New, not used yet", th.good),
            (false, _, false) => ("check", "Not used yet", th.good),
        };
        let room = head.width() - widgets::width(ui, note, TINY, Face::Medium) - 52.0;
        let name = widgets::fit(ui, head.left_center(), Align2::LEFT_CENTER, &row.name(), (16.0, Face::Bold, th.text), room);
        widgets::tag(ui, &th, pos2(name.right() + 12.0, head.center().y), icon, note, ink);
        ui.add_space(8.0);
        widgets::address(ui, &th, address, 15.0);
        ui.add_space(16.0);

        let wanted = self.receive.request && amount::parse(&self.receive.amount).is_some_and(|a| a > 0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(10.0, 8.0);
            if wanted && Button::new("Copy payment link", Kind::Main).icon("copy").show(ui, &th, 38.0).clicked() {
                ui.ctx().copy_text(link.to_string());
                self.say("Payment link copied");
            }

            if Button::new("Copy address", pick(wanted, Kind::Plain, Kind::Main)).icon("copy").show(ui, &th, 38.0).clicked() {
                ui.ctx().copy_text(address.to_string());
                self.say("Address copied");
            }

            if Button::new("New address", Kind::Plain).icon("plus").show(ui, &th, 38.0).clicked() {
                self.new_address();
            }
        });
        ui.add_space(22.0);
        self.offer_fields(ui, cx, index);
    }

    fn offer_fields(&mut self, ui: &mut Ui, cx: &Ctx, index: u32) {
        let th = cx.th;
        let gap = 14.0;
        let half = ((ui.available_width() - gap) / 2.0).min(306.0);
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(half);
                let head = widgets::label(ui, &th, "Label");
                let end = head.left() + widgets::width(ui, "Label", BODY, Face::Medium);
                widgets::left(ui, end + 8.0, head.top() + 10.0, "only you see this", (SMALL, Face::Regular, th.soft));
                let resp = Field::new(&mut self.receive.label).hint("Who or what is it for?").fill(ui, &th, 36.0);
                if resp.lost_focus() && self.receive.index == Some(index) {
                    let label = self.receive.label.clone();
                    self.save_label(index, &label);
                }
            });
            if !self.receive.request {
                return;
            }

            ui.add_space(gap);
            ui.vertical(|ui| {
                ui.set_width(half);
                widgets::label(ui, &th, "Amount to ask for");
                let bad = !self.receive.amount.trim().is_empty() && amount::parse(&self.receive.amount).is_none();
                Field::new(&mut self.receive.amount).hint("0.00").mono(BODY).suffix("XMR").error(bad).fill(ui, &th, 36.0);
            });
        });
    }

    fn qr_box(&mut self, ui: &mut Ui, data: &str) {
        if self.receive.qr.as_ref().is_none_or(|(d, _)| d != data) {
            self.receive.qr = qr_texture(ui.ctx(), data).map(|tex| (data.to_string(), tex));
        }

        let Some((_, tex)) = &self.receive.qr else { return };
        let ppp = ui.ctx().pixels_per_point();
        let side = tex.resolution()[0] as f32;
        let module = (236.0 * ppp / side).floor().max(2.0);
        ui.add(egui::Image::new(tex).fit_to_exact_size(egui::Vec2::splat(side * module / ppp)).corner_radius(4.0));
    }

    fn address_list(&mut self, ui: &mut Ui, cx: &Ctx, current: u32) {
        let th = cx.th;
        let head = widgets::row(ui, 50.0);
        widgets::left(ui, head.left(), head.center().y, "Your addresses", (BODY, Face::Medium, th.text));
        widgets::right(ui, head.right(), head.center().y, "Received, XMR", (TINY, Face::Medium, th.dim));
        let mut chosen = None;
        let mut copied = false;
        for row in self.cache.addresses.iter().rev() {
            let (hit, copy) = address_row(ui, cx, row, row.index == current, self.receive.fresh == Some(row.index));
            copied |= copy;
            if hit {
                chosen = Some(row.index);
            }
        }

        if copied {
            self.say("Address copied");
            return;
        }

        if chosen.is_some() {
            self.receive.index = chosen;
            self.receive.amount.clear();
        }
    }
}

fn address_row(ui: &mut Ui, cx: &Ctx, row: &AddrRow, on: bool, fresh: bool) -> (bool, bool) {
    let th = cx.th;
    widgets::rule(ui, &th);
    let rect = widgets::row(ui, 37.0);
    let back = rect.expand2(vec2(10.0, -1.0));
    let resp = widgets::click(ui, back, ("address", row.index));
    if !ui.is_rect_visible(rect) {
        return (false, false);
    }

    widgets::pickable(ui, &th, back, on, &resp);
    if on {
        let bar = Rect::from_min_size(pos2(back.left(), back.top() + 8.0), vec2(3.0, back.height() - 16.0));
        ui.painter().rect_filled(bar, 1.5, th.solid);
    }

    let y = rect.center().y;
    let middle = rect.left() + (rect.width() * 0.42).round();
    widgets::left(ui, rect.left(), y, &row.index.to_string(), (SMALL, Face::Mono, pick(on, th.text, th.dim)));
    let plain = row.label.is_empty() && row.index > 0;
    let name = pick(plain, "No label".to_string(), row.name());
    let used = pick(row.used, "used before", "not used yet");
    widgets::speak(&resp, egui::Role::Row, true, &format!("Address {}, {name}, {used}", row.index), Some(on));
    let face = pick(on, Face::Medium, Face::Regular);
    let mut room = middle - rect.left() - 50.0;
    if fresh {
        room -= 52.0;
    }

    let named = widgets::fit(ui, pos2(rect.left() + 38.0, y), Align2::LEFT_CENTER, &name, (BODY, face, pick(plain && !on, th.soft, th.text)), room);
    if fresh {
        widgets::tag(ui, &th, pos2(named.right() + 10.0, y), "", "New", th.good);
    }

    let end = widgets::left(ui, middle, y, &widgets::short(&row.address), (SMALL, Face::Mono, th.soft)).right();
    let copied = ui.push_id(row.index, |ui| widgets::copy_button(ui, &th, pos2(end + 20.0, y), "Copy address", &row.address)).inner;
    let (got, ink) = match (cx.hidden(), row.received) {
        (true, _) => (shown(cx, &digits(row.received)), th.soft),
        (false, 0) => ("Nothing yet".to_string(), th.dim),
        (false, value) => (digits(value), th.text),
    };
    let face = pick(row.received == 0 && !cx.hidden(), Face::Regular, Face::Mono);
    widgets::right(ui, rect.right(), y, &got, (SMALL, face, ink));

    (resp.clicked(), copied)
}

fn qr_texture(ctx: &egui::Context, data: &str) -> Option<egui::TextureHandle> {
    let code = qrcode::QrCode::with_error_correction_level(data.as_bytes(), qrcode::EcLevel::M).ok()?;
    let width = code.width();
    let quiet = 2;
    let side = width + quiet * 2;
    let mut pixels = vec![egui::Color32::WHITE; side * side];
    for (idx, cell) in code.to_colors().iter().enumerate() {
        if *cell == qrcode::Color::Dark {
            pixels[(idx / width + quiet) * side + idx % width + quiet] = rgb(0x0e0e10);
        }
    }

    let image = egui::ColorImage::new([side, side], pixels);

    Some(ctx.load_texture(format!("qr-{data}"), image, egui::TextureOptions::NEAREST))
}
