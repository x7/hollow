use std::collections::HashMap;
use std::sync::mpsc::{Receiver, channel};
use std::time::Instant;

use egui::{Align2, Rect, Ui, pos2, vec2};
use hollow_core::amount;
use hollow_core::node::{self, Node};

use crate::app::{Action, Ctx};
use crate::icons;
use crate::overview::{latency_text, route};
use crate::settings::{Settings, TOR_PROXY};
use crate::theme::{BODY, Face, SMALL, TINY, pick};
use crate::widgets::{self, Button, Field, Kind};

type Probe = Receiver<(String, Result<String, String>)>;

const SIDE: f32 = 232.0;
const SECTIONS: [(&str, &str); 3] = [("General", "sliders-horizontal"), ("Network", "server"), ("Privacy", "eye-off")];

pub struct Prefs {
    pub section: usize,
    network: &'static str,
    draft: Settings,
    new_node: String,
    results: HashMap<String, Result<String, String>>,
    probes: Vec<Probe>,
    testing: Vec<String>,
}

impl Prefs {
    pub fn new(settings: &Settings) -> Prefs {
        Prefs { section: 0, network: "mainnet", draft: settings.clone(), new_node: String::new(), results: HashMap::new(), probes: Vec::new(), testing: Vec::new() }
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &mut Ctx, rect: Rect) -> Option<Action> {
        self.poll();
        self.draft = cx.settings.clone();
        let th = cx.th;
        let wide = pick(rect.width() < 900.0, 200.0, SIDE);
        let side = Rect::from_min_max(rect.min, pos2(rect.left() + wide, rect.bottom()));
        let main = Rect::from_min_max(pos2(side.right(), rect.top()), rect.max);
        ui.painter().rect_filled(side, 0.0, th.nav);
        widgets::vline(ui, side.right() - 1.0, rect.top(), rect.bottom(), th.line);
        for (idx, (name, icon)) in SECTIONS.into_iter().enumerate() {
            let row = Rect::from_min_size(side.min + vec2(8.0, 12.0 + idx as f32 * 34.0), vec2(side.width() - 17.0, 32.0));
            if crate::wallet::side_row(ui, cx, row, name, icon, self.section == idx).clicked() {
                self.section = idx;
            }
        }

        match self.section {
            1 => self.network_page(ui, cx, main),
            idx => widgets::pane(ui, main, SECTIONS[idx].0, vec2(32.0, 18.0), |ui| {
                widgets::narrow(ui, 604.0, |ui| {
                    widgets::title(ui, &th, SECTIONS[idx].0);
                    ui.add_space(18.0);
                    match idx {
                        0 => self.general(ui, cx),
                        _ => self.privacy(ui, cx),
                    }
                });
            }),
        }

        if self.draft != cx.settings {
            cx.settings = self.draft.clone();
            return Some(Action::SettingsChanged);
        }

        None
    }

    fn poll(&mut self) {
        self.probes.retain(|rx| match rx.try_recv() {
            Ok((url, res)) => {
                self.results.insert(url, res);
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(_) => false,
        });
        self.testing.retain(|u| !self.results.contains_key(u));
    }

    fn general(&mut self, ui: &mut Ui, cx: &Ctx) {
        let th = cx.th;
        widgets::label(ui, &th, "Appearance");
        let rect = Rect::from_min_size(widgets::row(ui, 34.0).min, vec2(330.0, 34.0));
        let themes = [("dark", "Dark"), ("light", "Light"), ("system", "Match system")];
        let mut theme = themes.iter().map(|(key, _)| *key).find(|key| *key == self.draft.theme).unwrap_or("dark");
        if widgets::segments(ui, &th, rect, &themes, &mut theme) {
            self.draft.theme = theme.into();
        }

        ui.add_space(26.0);
        widgets::label(ui, &th, "Wallet icons");
        widgets::check(ui, &th, &mut self.draft.accents, "Allow an accent colour for each wallet");
        hint(ui, cx, "Adds a small set of muted colours to the icon picker. When this is off, every icon stays grey or orange.");
        ui.add_space(26.0);
        widgets::label(ui, &th, "Wallet files");
        let dir = hollow_core::wallet::wallet_dir(&cx.home).display().to_string();
        let text = widgets::path_text(ui, &dir, SMALL, Face::Mono, ui.available_width());
        widgets::line(ui, 24.0, &text, (SMALL, Face::Mono, th.text));
        widgets::para(ui, "Each file is encrypted with Argon2id and XChaCha20-Poly1305.", SMALL, th.soft);
    }

    fn privacy(&mut self, ui: &mut Ui, cx: &Ctx) {
        let th = cx.th;
        widgets::label(ui, &th, "Balances");
        widgets::check(ui, &th, &mut self.draft.hide_balance, "Hide balances and amounts");
        hint(ui, cx, "Hold Space inside a wallet to look for a moment. Ctrl+H switches this on and off.");
        ui.add_space(26.0);
        widgets::label(ui, &th, "Auto-lock");
        let rect = Rect::from_min_size(widgets::row(ui, 34.0).min, vec2(440.0, 34.0));
        let times = [(0, "Never"), (5, "5 min"), (10, "10 min"), (30, "30 min"), (60, "1 hour")];
        widgets::segments(ui, &th, rect, &times, &mut self.draft.autolock_minutes);
        ui.add_space(8.0);
        widgets::para(ui, "Locks every open wallet and wipes its keys from memory when you've been away. Ctrl+L locks them right now.", SMALL, th.soft);
        ui.add_space(26.0);
        widgets::label(ui, &th, "On the network");
        widgets::para(ui, "Your keys never leave this computer. The node can't see your balance, but it does see your IP address unless you go through Tor. That setting is under Network.", SMALL, th.soft);
    }

    fn network_page(&mut self, ui: &mut Ui, cx: &mut Ctx, rect: Rect) {
        let th = cx.th;
        crate::network::watch(ui.ctx(), cx, self.network);
        let (main, side) = widgets::rail(ui, &th, rect, 380.0, 460.0);
        widgets::pane(ui, main, "network", vec2(32.0, 18.0), |ui| {
            widgets::narrow(ui, 640.0, |ui| {
                let head = widgets::title(ui, &th, "Network");
                let spot = Rect::from_min_size(pos2(head.right() - 200.0, head.top()), vec2(200.0, 32.0));
                widgets::segments(ui, &th, spot, &[("mainnet", "Mainnet"), ("stagenet", "Stagenet")], &mut self.network);
                ui.add_space(20.0);
                self.nodes(ui, cx);
                ui.add_space(30.0);
                self.routing(ui, cx);
            });
        });
        let Some(side) = side else { return };
        ui.painter().rect_filled(Rect::from_min_max(side.min + vec2(1.0, 0.0), side.max), 0.0, th.nav);
        widgets::pane(ui, side, "node", vec2(28.0, 18.0), |ui| self.node_facts(ui, cx));
    }

    fn nodes(&mut self, ui: &mut Ui, cx: &Ctx) {
        let th = cx.th;
        widgets::label(ui, &th, "Nodes");
        let current = self.draft.node(self.network);
        for url in self.draft.choices(self.network) {
            let (picked, test) = node_row(ui, cx, &url, url == current, self.results.get(&url), self.testing.contains(&url));
            if test {
                self.probe(cx, self.network, &url);
            }

            if picked {
                self.draft.nodes.insert(self.network.to_string(), url);
            }
        }

        widgets::rule(ui, &th);
        ui.add_space(14.0);
        self.add_node(ui, cx);
    }

    fn add_node(&mut self, ui: &mut Ui, cx: &Ctx) {
        let th = cx.th;
        let rect = widgets::row(ui, 36.0);
        let spot = Rect::from_min_max(rect.min, rect.max - vec2(90.0, 0.0));
        let resp = Field::new(&mut self.new_node).hint("Your own node: host:port, http://\u{2026} or .onion").at(ui, &th, spot);
        let ready = !self.new_node.trim().is_empty();
        let spot = Rect::from_min_max(pos2(rect.right() - 80.0, rect.top()), rect.max);
        let add = Button::new("Add", Kind::Plain).enabled(ready).at(ui, &th, spot).clicked() || widgets::entered(ui, &resp);
        if !add || !ready {
            return;
        }

        let url = node::normalize(&self.new_node);
        self.new_node.clear();
        let list = self.draft.custom.entry(self.network.to_string()).or_default();
        if !list.contains(&url) {
            list.push(url.clone());
        }

        self.draft.nodes.insert(self.network.to_string(), url);
    }

    fn probe(&mut self, cx: &Ctx, network: &str, url: &str) {
        let (tx, rx) = channel();
        let url = url.to_string();
        let net = network.to_string();
        let proxy = self.draft.proxy();
        self.results.remove(&url);
        self.testing.push(url.clone());
        cx.rt.spawn(async move {
            let started = Instant::now();
            let res = async {
                let node = Node::connect(&url, proxy.as_deref()).await.map_err(|e| e.to_string())?;
                let info = node.check_network(&net).await.map_err(|e| e.to_string())?;
                let synced = match info.synchronized || info.target <= info.height {
                    true => "",
                    false => " \u{b7} still syncing itself",
                };
                Ok(format!("Block {} \u{b7} {} ms{synced}", info.height, started.elapsed().as_millis()))
            };
            let out = tokio::time::timeout(std::time::Duration::from_secs(25), res).await.unwrap_or_else(|_| Err("Timed out".into()));
            let _ = tx.send((url, out));
        });
        self.probes.push(rx);
    }

    fn routing(&mut self, ui: &mut Ui, cx: &Ctx) {
        let th = cx.th;
        let mut tor = self.draft.proxy.trim() == TOR_PROXY;
        if widgets::check(ui, &th, &mut tor, "Connect through Tor").changed() {
            self.draft.proxy = pick(tor, TOR_PROXY, "").to_string();
        }

        hint(ui, cx, "Hides your IP address from the node. Tor has to be running on this computer, on 127.0.0.1:9050.");
        ui.add_space(20.0);
        widgets::label(ui, &th, "Or another SOCKS5 proxy");
        widgets::narrow(ui, 340.0, |ui| {
            Field::new(&mut self.draft.proxy).hint("socks5h://host:port").mono(SMALL).fill(ui, &th, 36.0);
        });
        let current = self.draft.node(self.network);
        if self.draft.proxy.trim().is_empty() && node::is_plain_http(&current) && !node::is_local(&current) {
            ui.add_space(14.0);
            let msg = format!("Your {} node uses plain HTTP, so your network can see the traffic. Pick an https node or use Tor.", self.network);
            widgets::note(ui, "triangle-alert", th.accent, &msg, th.text);
        }
    }

    fn node_facts(&mut self, ui: &mut Ui, cx: &Ctx) {
        let th = cx.th;
        let url = cx.settings.node(self.network);
        widgets::line(ui, 32.0, &widgets::node_host(&url), (16.0, Face::Bold, th.text));
        let (ink, state) = match &cx.net.result {
            Some(Ok(_)) => (th.good, pick(route(cx) == "Direct", "Connected directly".to_string(), format!("Connected through {}", route(cx)))),
            Some(Err(_)) => (th.bad, "Not reachable".into()),
            None => (th.accent, "Checking".into()),
        };
        let rect = widgets::row(ui, 24.0);
        widgets::dot(ui, pos2(rect.left() + 4.0, rect.center().y), ink);
        widgets::left(ui, rect.left() + 16.0, rect.center().y, &state, (SMALL, Face::Regular, th.soft));
        if let Some(Err(why)) = &cx.net.result {
            widgets::para(ui, why, SMALL, th.bad);
        }

        ui.add_space(12.0);
        if let Some(Ok((info, _))) = &cx.net.result {
            let secure = pick(node::is_plain_http(&url), "No", "Yes");
            let rows = [("Block height", amount::group(info.height)), ("Latency", latency_text(&cx.net)), ("Monero version", info.version.clone()), ("Encrypted (TLS)", secure.into())];
            for (name, value) in rows.iter().filter(|(_, value)| !value.is_empty()) {
                widgets::rule(ui, &th);
                ui.add_space(3.0);
                widgets::fact(ui, &th, name, value, Face::Mono);
                ui.add_space(3.0);
            }
        }

        widgets::rule(ui, &th);
        ui.add_space(20.0);
        widgets::line(ui, 28.0, "What a node can see", (BODY, Face::Medium, th.text));
        widgets::para(ui, "It sees which blocks you ask for and the transactions you send. It can't see your balance, your addresses or your keys. Running your own node is the most private choice.", SMALL, th.soft);
    }
}

fn hint(ui: &mut Ui, cx: &Ctx, s: &str) {
    widgets::indented(ui, 26.0, s, cx.th.soft);
}

fn node_row(ui: &mut Ui, cx: &Ctx, url: &str, on: bool, result: Option<&Result<String, String>>, testing: bool) -> (bool, bool) {
    let th = cx.th;
    widgets::rule(ui, &th);
    let rect = widgets::row(ui, 51.0);
    let resp = widgets::click(ui, rect.expand2(vec2(10.0, -1.0)), ("node", url));
    widgets::speak(&resp, egui::Role::RadioButton, true, &format!("Node {}", widgets::node_host(url)), Some(on));
    widgets::pickable(ui, &th, rect.expand2(vec2(10.0, -1.0)), false, &resp);
    let y = rect.center().y;
    let mark = pos2(rect.left() + 8.0, y);
    ui.painter().circle_stroke(mark, 7.0, egui::Stroke::new(1.5, pick(on, th.solid, th.dim)));
    if on {
        ui.painter().circle_filled(mark, 3.5, th.solid);
    }

    let plain = node::is_plain_http(url) && !node::is_local(url);
    let (note, ink) = match (result, testing) {
        (_, true) => ("Testing".to_string(), th.soft),
        (Some(Ok(msg)), _) => (msg.clone(), th.good),
        (Some(Err(msg)), _) => (msg.clone(), th.bad),
        (None, false) => (pick(plain, "Plain HTTP", "Encrypted connection").to_string(), th.soft),
    };
    let x = rect.left() + 30.0;
    let room = rect.width() - 150.0;
    widgets::fit(ui, pos2(x, y - 9.0), Align2::LEFT_CENTER, &widgets::node_host(url), (SMALL, Face::Mono, th.text), room);
    widgets::fit(ui, pos2(x, y + 10.0), Align2::LEFT_CENTER, &note, (TINY, Face::Regular, ink), room);
    let spot = Rect::from_min_size(pos2(rect.right() - 60.0, y - 15.0), vec2(60.0, 30.0));
    let test = ui.push_id(url, |ui| Button::new("Test", Kind::Bare).enabled(!testing).at(ui, &th, spot)).inner;
    if on {
        icons::draw(ui.painter(), pos2(spot.left() - 22.0, y), 15.0, "check", th.good);
    }

    (resp.clicked() && !test.hovered(), test.clicked())
}
