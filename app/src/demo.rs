use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use egui::{ColorImage, ScreenshotCallback, ViewportCommand};
use hollow_core::node::Info;
use hollow_core::state::{Account, LOCK_BLOCKS, Owned, Sent, TxInfo, WalletState};
use hollow_core::sync::Progress;
use hollow_core::wallet::{Restore, Wallet, wallet_dir};
use hollow_core::{Network, amount, keys};
use tokio::runtime::Handle;

use crate::app::{Active, App};
use crate::home::Home;
use crate::looks::Look;
use crate::manage::{Modal, Secret};
use crate::network::Network as NodeInfo;
use crate::session::{Conn, Status};
use crate::wallet::{Sub, WalletPage};

const TIP: u64 = 3_829_416;
const FEE: u64 = 30_620_000;
const HOUR: u64 = 3600;
const DAY: u64 = 24 * HOUR;
const PASSWORD: &str = "fictional";

const WALLETS: [(&str, &str, u64); 11] = [
    ("Everyday", "wallet", 0),
    ("Savings", "vault", 0),
    ("Freelance", "briefcase", 0),
    ("Cold storage", "snowflake", 1),
    ("Donations", "heart", 3),
    ("Shop float", "store", 5),
    ("Travel", "globe", 8),
    ("Business", "building", 16),
    ("Band fund", "music", 19),
    ("Old laptop", "laptop", 33),
    ("Household", "house", 45),
];

type Scene = (&'static str, fn(&mut Demo, &egui::Context));

const SCENES: [Scene; 35] = [
    ("01-empty", |d, _| d.folder("empty")),
    ("02-one-wallet", |d, _| d.folder("one")),
    ("03-many-wallets", |d, _| d.manager("Cold storage")),
    ("04-choose-icon", |d, _| {
        d.manager("Donations");
        d.app.home.picking = true;
    }),
    ("05-create", |d, _| d.wizard(false, 0)),
    ("06-password", |d, _| d.wizard(false, 1)),
    ("07-restore", |d, _| d.wizard(true, 0)),
    ("08-overview", |d, _| d.page(Sub::Overview)),
    ("09-hidden-balances", |d, _| {
        d.page(Sub::Overview);
        d.app.cx.settings.hide_balance = true;
    }),
    ("10-history", |d, _| {
        d.page(Sub::History);
        let page = &mut d.app.tabs[0].page;
        page.history.picked = Some(hash(3));
    }),
    ("11-send", |d, _| d.send(None)),
    ("12-confirm", |d, _| d.send(Some(FEE))),
    ("13-receive", |d, _| d.page(Sub::Receive)),
    ("14-wallet", |d, _| d.page(Sub::Manage)),
    ("15-unlock", |d, _| {
        d.app.active = Active::Wallet(3);
        let page = &mut d.app.tabs[2].page;
        page.unlock = "guess".into();
        page.unlock_error = Some("Wrong password.".into());
    }),
    ("16-syncing", |d, _| d.app.active = Active::Wallet(2)),
    ("17-node-settings", |d, _| d.prefs(1)),
    ("18-privacy-settings", |d, _| d.prefs(2)),
    ("19-accent-colours", |d, _| {
        d.app.cx.settings.accents = true;
        d.manager("Donations");
        d.app.home.picking = true;
    }),
    ("20-light", |d, _| {
        d.page(Sub::Overview);
        d.app.cx.settings.theme = "light".into();
    }),
    ("21-small-window", |d, ctx| {
        d.page(Sub::Overview);
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(egui::vec2(760.0, 540.0)));
    }),
    ("22-small-send", |d, ctx| {
        d.send(Some(FEE));
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(egui::vec2(760.0, 540.0)));
    }),
    ("23-hidden-send-all", |d, ctx| {
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(egui::vec2(1280.0, 800.0)));
        d.send_all();
    }),
    ("24-remove-wallet", |d, _| d.remove(false)),
    ("25-remove-last-check", |d, _| d.remove(true)),
    ("26-restored", |d, _| {
        d.page(Sub::Overview);
        d.app.tabs[0].page.say_for("Wallet restored. Looking for payments from block 3,298,110 onwards.", 7.0);
    }),
    ("27-word-suggestions", |d, ctx| {
        d.wizard(true, 0);
        let Some(wizard) = d.app.home.wizard() else { return };
        wizard.form.words = ["pave", "dance", "ac"].map(|w| w.to_string().into()).to_vec();
        wizard.skip_focus();
        ctx.memory_mut(|m| m.request_focus(crate::wizard::word_id(2)));
    }),
    ("28-light-wallets", |d, _| {
        d.app.cx.settings.theme = "light".into();
        d.manager("Cold storage");
    }),
    ("29-light-confirm", |d, _| {
        d.app.cx.settings.theme = "light".into();
        d.send(Some(FEE));
    }),
    ("30-light-history", |d, _| {
        d.app.cx.settings.theme = "light".into();
        d.page(Sub::History);
        d.app.tabs[0].page.history.picked = Some(hash(3));
    }),    ("31-phrase-chinese", |d, _| d.phrase(PHRASES[0])),
    ("32-phrase-traditional", |d, _| d.phrase(PHRASES[1])),
    ("33-phrase-japanese", |d, _| d.phrase(PHRASES[2])),
    ("34-phrase-korean", |d, _| d.phrase(PHRASES[3])),
    ("35-long-names", |d, _| {
        d.remove(true);
        let page = &mut d.app.tabs[0].page;
        let long = Path::new("/home/someone/Documents/Finances/Haushalt und Renovierung 2027/Monero wallets/Familie Øster-Ægidius");
        let real = (std::mem::replace(&mut page.path, long.join("haushaltskasse-für-die-renovierung.hollow")), page.name.clone());
        page.name = "Haushaltskasse für die Renovierung 2027 – Familie Øster-Ægidius 家族の貯金".into();
        d.real = Some(real);
    }),
];

const PHRASES: [&str; 4] = [
    "\u{9700} \u{6d01} \u{4e43} \u{6db2} \u{5efa} \u{8ba2} \u{591f} \u{8017} \u{6a2a} \u{7edd} \u{535a} \u{9500} \u{53f8} \u{821e} \u{6bd4} \u{4e5d} \u{8377} \u{6c89} \u{6597} \u{867e} \u{8881} \u{5207} \u{64ad} \u{987a} \u{4e8c}",
    "\u{5c16} \u{8239} \u{722c} \u{5e38} \u{8a8d} \u{6301} \u{675c} \u{904b} \u{4e95} \u{6c23} \u{7c73} \u{6cb8} \u{52c3} \u{6fdf} \u{98ef} \u{754c}",
    "\u{3060}\u{3080}\u{308b} \u{3057}\u{3093}\u{305b}\u{3044}\u{3058} \u{3044}\u{307f}\u{3093} \u{305f}\u{3093}\u{3068}\u{3046} \u{304a}\u{3046}\u{3079}\u{3044} \u{304d}\u{3093}\u{3058}\u{3087} \u{3066}\u{307b}\u{3093} \u{3066}\u{306c}\u{304d} \u{3061}\u{306c}\u{304d} \u{3044}\u{3084}\u{3059} \u{3061}\u{3053}\u{304f} \u{3061}\u{307e}\u{305f} \u{3057}\u{306e}\u{3050} \u{3044}\u{3063}\u{3061} \u{304d}\u{308d}\u{304f} \u{3044}\u{3061}\u{308a}\u{3085}\u{3046} \u{305f}\u{308c}\u{308b} \u{304a}\u{3053}\u{3059} \u{3051}\u{3093}\u{307f}\u{3093} \u{3058}\u{3085}\u{3093}\u{3070}\u{3093} \u{304a}\u{3069}\u{308d}\u{304b}\u{3059} \u{305f}\u{305f}\u{304f} \u{3048}\u{3093}\u{3061}\u{3087}\u{3046} \u{3060}\u{3093}\u{308f} \u{3053}\u{304f}\u{306a}\u{3044}",
    "\u{1107}\u{1175}\u{11ba}\u{110c}\u{116e}\u{11af}\u{1100}\u{1175} \u{1103}\u{1171}\u{11ba}\u{1106}\u{1169}\u{1109}\u{1173}\u{11b8} \u{1109}\u{1161}\u{1110}\u{116e}\u{1105}\u{1175} \u{110c}\u{1165}\u{11bc}\u{110b}\u{1169} \u{1103}\u{1162}\u{1112}\u{1161}\u{11b8}\u{1109}\u{1175}\u{11af} \u{1100}\u{1175}\u{1107}\u{1165}\u{11b8} \u{1100}\u{1173}\u{11b7}\u{110b}\u{1162}\u{11a8} \u{1109}\u{1165}\u{11af}\u{1110}\u{1161}\u{11bc} \u{1112}\u{1172}\u{1109}\u{1175}\u{11a8} \u{110e}\u{1171}\u{110b}\u{1165}\u{11b8} \u{110b}\u{1171}\u{11ba}\u{1109}\u{1161}\u{1105}\u{1161}\u{11b7} \u{1112}\u{1161}\u{11a8}\u{1107}\u{1165}\u{11ab} \u{1111}\u{1167}\u{11ab}\u{1112}\u{1175} \u{110c}\u{1165}\u{11ab}\u{1105}\u{1161}\u{1103}\u{1169} \u{110b}\u{116a}\u{11ab}\u{1109}\u{1165}\u{11bc} \u{1109}\u{1175}\u{11af}\u{1109}\u{1173}\u{11b8}",
];

pub struct Demo {
    pub app: App,
    root: PathBuf,
    other: String,
    stash: Vec<crate::app::Tab>,
    real: Option<(PathBuf, String)>,
    shots: Option<PathBuf>,
    scene: usize,
    frames: u32,
    since: Option<std::time::Instant>,
    slot: Arc<Mutex<Option<Arc<ColorImage>>>>,
}

pub fn home() -> PathBuf {
    let root = std::env::temp_dir().join(format!("hollow-demo-{}", std::process::id()));

    root.join("many")
}

fn now() -> u64 {
    keys::now()
}

fn xmr(text: &str) -> u64 {
    amount::parse(text).expect("demo amount")
}

fn hash(seed: u64) -> [u8; 32] {
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x5bf0_3635;

    std::array::from_fn(|_| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;

        (state >> 24) as u8
    })
}

fn coin(tx: [u8; 32], key: u64, height: u64, value: u64, account: u32, index: u32) -> Owned {
    Owned {
        blob: String::new(),
        tx,
        key: hash(key + 5000),
        key_image: None,
        height,
        amount: value,
        account,
        index,
        unlock_height: height + LOCK_BLOCKS,
        spent: None,
        spent_height: None,
        pending: None,
        frozen: false,
    }
}

fn receive(state: &mut WalletState, n: u64, value: &str, index: u32, confirmations: u64, ago: u64) {
    let height = TIP + 1 - confirmations;
    state.outputs.push(coin(hash(n), n, height, xmr(value), 0, index));
    state.txs.insert(hex::encode(hash(n)), TxInfo { height: Some(height), timestamp: now() - ago, ..Default::default() });
}

fn pay(state: &mut WalletState, n: u64, value: &str, change: &str, to: &str, confirmations: u64, ago: u64) {
    let height = (confirmations > 0).then(|| TIP + 1 - confirmations);
    let sent = Sent { to: vec![(to.into(), xmr(value))], amount: xmr(value), change: xmr(change), tx_key: hex::encode(hash(n + 900)), account: 0, created: now() - ago, own: Vec::new() };
    state.txs.insert(hex::encode(hash(n)), TxInfo { height, timestamp: now() - ago, fee: FEE, sent: Some(sent), ..Default::default() });
    match height {
        Some(height) if change != "0" => state.outputs.push(coin(hash(n), n, height, xmr(change), 0, 0)),
        None => state.outputs.push(Owned { pending: Some(hash(n)), ..coin(hash(n + 800), n, TIP - 9000, xmr(value) + FEE + xmr(change), 0, 0) }),
        _ => {}
    }
}

fn address(seed: u32) -> String {
    use std::sync::OnceLock;
    static KEYS: OnceLock<keys::Keys> = OnceLock::new();
    let keys = KEYS.get_or_init(|| keys::Mnemonic::generate().keys(Network::Mainnet));

    keys.address(1, seed).to_string()
}

fn fill(state: &mut WalletState) {
    state.tip = TIP;
    state.scanned = TIP + 1;
    state.restore_height = 3_298_110;
    let labels = ["Primary address", "Invoice 0136", "Invoice 0138", "Market stall", "Invoice 0139", "", "Invoice 0141", "Invoice 0142", "Ana, rent share", ""];
    state.accounts = vec![Account { label: "Main".into(), labels: labels.map(String::from).to_vec() }, Account::new("Freelance"), Account::new("Rent")];

    pay(state, 1, "0.1250", "1.4246", &address(1), 0, HOUR / 4);
    receive(state, 2, "0.8500", 7, 4, HOUR / 3);
    pay(state, 3, "0.3180", "1.1462", &address(2), 812, 27 * HOUR);
    receive(state, 4, "2.4000", 6, 640, 21 * HOUR);
    pay(state, 5, "1.0000", "0", &address(3), 2105, 3 * DAY);
    receive(state, 6, "0.0725", 3, 2890, 4 * DAY);
    receive(state, 7, "0.1140", 3, 2898, 4 * DAY + HOUR / 2);
    receive(state, 8, "0.0410", 3, 2960, 4 * DAY + 3 * HOUR);
    pay(state, 9, "0.0899", "0", &address(4), 4510, 6 * DAY);
    receive(state, 10, "5.0000", 0, 6600, 9 * DAY);
    pay(state, 11, "0.5600", "0", &address(5), 8700, 12 * DAY);
    receive(state, 12, "1.2000", 4, 10200, 14 * DAY);
    pay(state, 13, "0.2140", "0", &address(6), 13050, 18 * DAY);
    receive(state, 14, "1.8500", 2, 16700, 23 * DAY);
    pay(state, 15, "0.0450", "0", &address(7), 18900, 26 * DAY);
    receive(state, 16, "0.9600", 1, 21700, 30 * DAY);
    state.outputs.push(coin(hash(40), 40, TIP - 9000, xmr("6.4200"), 1, 0));
    state.outputs.push(coin(hash(41), 41, TIP - 9000, xmr("2.1000"), 2, 0));
}

fn status(scanned: u64) -> Status {
    Status {
        conn: Conn::Online,
        progress: Progress { start: 3_298_110, scanned, tip: TIP, blocks_per_sec: 212.4 },
        node: "https://node.example.net:18089".into(),
        node_height: TIP,
        rev: 1,
        ..Default::default()
    }
}

fn make(home: &Path, name: &str) -> Wallet {
    let restore = match name {
        "Cold storage" | "Donations" => {
            let keys = keys::Mnemonic::generate().keys(Network::Mainnet);

            Restore::Keys { address: keys.address(0, 0).to_string(), view: keys.view_hex().to_string(), spend: None }
        }
        _ => Restore::Fresh,
    };

    Wallet::create(home, name, PASSWORD, Network::Mainnet, restore, None).map(|(wallet, _)| wallet).expect("demo wallet")
}

fn stamp(home: &Path, rows: &[(PathBuf, u64)]) {
    let time = |days: u64| serde_json::json!({ "secs_since_epoch": now() - days * DAY, "nanos_since_epoch": 0 });
    let table: serde_json::Map<String, serde_json::Value> = rows
        .iter()
        .map(|(path, days)| (path.file_name().unwrap().to_string_lossy().into_owned(), serde_json::json!({ "created": time(days + 330), "opened": time(*days) })))
        .collect();
    crate::recent::write_json(home, "recent.json", &table);
}

pub fn start(cc: &eframe::CreationContext, rt: Handle, home: PathBuf) -> Box<dyn eframe::App> {
    Box::new(build(cc, rt, home))
}

fn build(cc: &eframe::CreationContext, rt: Handle, home: PathBuf) -> Demo {
    let root = home.parent().expect("demo folder").to_path_buf();
    for name in ["empty", "one"] {
        let _ = hollow_core::vault::ensure_private_dir(&wallet_dir(&root.join(name)));
    }

    let one = make(&root.join("one"), "Everyday");
    stamp(&root.join("one"), &[(one.path().to_path_buf(), 1)]);
    let mut wallets: Vec<Wallet> = WALLETS.iter().map(|(name, _, _)| make(&home, name)).collect();
    let rows: Vec<(PathBuf, u64)> = wallets.iter().zip(WALLETS).map(|(w, (_, _, days))| (w.path().to_path_buf(), days)).collect();
    stamp(&home, &rows);
    let node = serde_json::json!({ "nodes": { "mainnet": "https://node.example.net:18089" }, "custom": { "mainnet": ["https://node.example.net:18089"] } });
    crate::recent::write_json(&home, "settings.json", &node);

    let mut app = App::new(cc, rt, home.clone());
    for ((path, _), (_, icon, _)) in rows.iter().zip(WALLETS) {
        app.cx.looks.set(&home, path, Look { icon: icon.into(), accent: None });
    }

    for (wallet, scanned) in wallets.drain(..3).zip([TIP + 1, 3_627_500, TIP + 1]) {
        let mut wallet = wallet;
        fill(&mut wallet.state);
        app.add_tab(Box::new(WalletPage::fixed(wallet, status(scanned))));
    }

    app.tabs[2].page.lock(Some(10));
    let info = Info { height: TIP, target: TIP, network: "mainnet".into(), synchronized: true, version: "0.18.4.3".into(), ..Default::default() };
    app.cx.net = NodeInfo::fixed(info, 48);
    app.refresh_open();

    let shots = std::env::var_os("HOLLOW_SHOTS").map(PathBuf::from);
    let scene = std::env::var("HOLLOW_SCENE").ok().and_then(|s| s.parse().ok()).unwrap_or(7);
    let mut demo = Demo { app, root, other: address(42), stash: Vec::new(), real: None, scene: if_shots(&shots, scene), shots, frames: 0, since: Some(std::time::Instant::now()), slot: Default::default() };
    demo.set(&cc.egui_ctx);

    demo
}

fn if_shots(shots: &Option<PathBuf>, scene: usize) -> usize {
    match shots {
        Some(_) => 0,
        None => scene.min(SCENES.len() - 1),
    }
}

impl Demo {
    fn set(&mut self, ctx: &egui::Context) {
        self.app.tabs.append(&mut self.stash);
        if let Some((path, name)) = self.real.take() {
            self.app.tabs[0].page.path = path;
            self.app.tabs[0].page.name = name;
        }

        self.app.refresh_open();
        self.app.cx.settings.hide_balance = false;
        self.app.cx.settings.accents = false;
        self.app.cx.settings.theme = "dark".into();
        self.app.cx.home = self.root.join("many");
        self.app.home = Home::new(&self.app.cx);
        ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
        SCENES[self.scene].1(self, ctx);
    }

    fn folder(&mut self, name: &str) {
        self.stash = std::mem::take(&mut self.app.tabs);
        self.app.refresh_open();
        self.app.active = Active::Home;
        self.app.cx.home = self.root.join(name);
        let kept = std::mem::replace(&mut self.app.cx.recent, crate::recent::Recent::load(&self.app.cx.home));
        self.app.home = Home::new(&self.app.cx);
        if name == "empty" {
            self.app.cx.recent = kept;
        }
    }

    fn manager(&mut self, name: &str) {
        self.app.cx.recent = crate::recent::Recent::load(&self.app.cx.home);
        self.app.active = Active::Home;
        self.app.home = Home::new(&self.app.cx);
        self.app.home.selected = Some(wallet_dir(&self.app.cx.home).join(hollow_core::wallet::file_name(name)));
    }

    fn wizard(&mut self, restoring: bool, step: isize) {
        self.manager("Everyday");
        self.app.home.begin(restoring);
        let Some(wizard) = self.app.home.wizard() else { return };
        wizard.form.name = "House deposit".into();
        wizard.form.look.icon = "house".into();
        wizard.form.password = PASSWORD.to_string().into();
        wizard.form.confirm = PASSWORD.to_string().into();
        wizard.form.words = (0..6).map(|n| format!("example{n}").into()).collect();
        wizard.go(step);
    }

    fn page(&mut self, sub: Sub) {
        self.app.active = Active::Wallet(1);
        let page = &mut self.app.tabs[0].page;
        page.sub = sub;
        page.modal = None;
        page.say_for("", 0.0);
        page.history = Default::default();
    }

    fn send(&mut self, fee: Option<u64>) {
        self.page(Sub::Send);
        self.app.tabs[0].page.send.fill(&self.other, "1.5000", fee);
    }

    fn send_all(&mut self) {
        self.page(Sub::Send);
        self.app.cx.settings.hide_balance = true;
        self.app.tabs[0].page.send.fill_all(&self.other, "12.7837", FEE);
    }

    fn remove(&mut self, last: bool) {
        self.page(Sub::Manage);
        self.app.tabs[0].page.modal = Some(Modal::Remove { password: PASSWORD.into(), sure: true, last, error: None });
    }

    fn phrase(&mut self, words: &str) {
        self.page(Sub::Manage);
        let shown = Some(vec![("Recovery phrase".into(), words.to_string().into())]);
        self.app.tabs[0].page.modal = Some(Modal::Reveal { what: Secret::Seed, password: String::new(), shown, error: None });
    }

    fn prefs(&mut self, section: usize) {
        self.app.prefs.section = section;
        self.app.active = Active::Settings;
    }

    fn shoot(&mut self, ctx: &egui::Context) {
        let Some(dir) = self.shots.clone() else { return };
        ctx.request_repaint();
        self.frames += 1;
        if self.frames > 12 && self.since.is_some_and(|t| t.elapsed().as_millis() > 700) {
            self.since = None;
            let slot = self.slot.clone();
            let store = move |image| *slot.lock().expect("screenshot slot") = Some(image);
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(ScreenshotCallback::new(store)));
        }

        let Some(image) = self.slot.lock().expect("screenshot slot").take() else { return };
        let file = format!("{}.{}x{}.rgba", SCENES[self.scene].0, image.width(), image.height());
        std::fs::write(dir.join(file), image.as_raw()).expect("screenshot saved");
        self.scene += 1;
        self.frames = 0;
        self.since = Some(std::time::Instant::now());
        if self.scene == SCENES.len() {
            self.scene = 0;
            self.shots = None;
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }

        self.set(ctx);
    }
}

impl Drop for Demo {
    fn drop(&mut self) {
        self.app.tabs.clear();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl eframe::App for Demo {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.app.ui(ui, frame);
        self.shoot(&ctx);
    }
}

#[cfg(test)]
#[path = "screens.rs"]
mod screens;
