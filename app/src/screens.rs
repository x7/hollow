use egui::{Event, Key, Modifiers, RawInput, Rect, Shape, Vec2, pos2, vec2};
use hollow_core::send::TransferError;

use super::*;
use crate::manage::Secret;
use crate::send::{SendFlow, Step};
use crate::theme::pick;
use crate::session::Reply;
use crate::wallet::digits;

const LARGE: Vec2 = vec2(1280.0, 800.0);
const SMALL: Vec2 = vec2(760.0, 540.0);
const LEAST: Vec2 = vec2(680.0, 440.0);
const SHALLOW: Vec2 = vec2(1280.0, 420.0);
const TINY: Vec2 = vec2(640.0, 400.0);

struct Rig {
    demo: Demo,
    ctx: egui::Context,
    _rt: tokio::runtime::Runtime,
    size: Vec2,
    time: f64,
    heard: Vec<Heard>,
    focus: Option<String>,
}

struct Heard {
    role: egui::Role,
    label: Option<String>,
    value: Option<String>,
}

struct Seen {
    text: String,
    rect: Rect,
    visible: bool,
}

impl Rig {
    fn new(name: &str) -> Rig {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let home = std::env::temp_dir().join(format!("hollow-screens-{name}-{}", std::process::id())).join("many");
        hollow_core::vault::ensure_private_dir(&wallet_dir(&home)).unwrap();
        let demo = build(&eframe::CreationContext::_new_kittest(ctx.clone()), rt.handle().clone(), home);

        Rig { demo, ctx, _rt: rt, size: LARGE, time: 0.0, heard: Vec::new(), focus: None }
    }

    fn frame(&mut self, events: Vec<Event>) -> Vec<Seen> {
        self.time += 0.1;
        let input = RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), self.size)), time: Some(self.time), events, ..Default::default() };
        let mut host = eframe::Frame::_new_kittest();
        let app = &mut self.demo.app;
        let out = self.ctx.run_ui(input, |ui| eframe::App::ui(app, ui, &mut host));
        let update = out.platform_output.accesskit_update;
        self.focus = update.as_ref().and_then(|u| u.nodes.iter().find(|(id, _)| *id == u.focus)).and_then(|(_, n)| n.label().map(str::to_string));
        self.heard = update.map(|u| u.nodes.into_iter().map(|(_, n)| Heard { role: n.role(), label: n.label().map(str::to_string), value: n.value().map(str::to_string) }).collect()).unwrap_or_default();
        let mut seen = Vec::new();
        for clipped in out.shapes {
            read(&clipped.shape, clipped.clip_rect, &mut seen);
        }

        seen
    }

    fn settle(&mut self) -> Vec<Seen> {
        for _ in 0..8 {
            self.frame(Vec::new());
        }

        self.frame(Vec::new())
    }

    fn page(&mut self) -> &mut WalletPage {
        &mut self.demo.app.tabs[0].page
    }

    fn press(&mut self, key: Key) -> Vec<Seen> {
        let event = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
        self.frame(vec![event(true)]);
        self.frame(vec![event(false)]);

        self.settle()
    }
}

fn read(shape: &Shape, clip: Rect, seen: &mut Vec<Seen>) {
    match shape {
        Shape::Vec(list) => list.iter().for_each(|s| read(s, clip, seen)),
        Shape::Text(text) => {
            let rect = text.visual_bounding_rect();
            seen.push(Seen { text: text.galley.text().to_string(), rect, visible: clip.expand(1.0).contains_rect(rect) });
        }
        _ => {}
    }
}

fn secrets(page: &WalletPage) -> Vec<String> {
    let cache = &page.cache;
    let mut values = vec![cache.balance.total, cache.balance.unlocked, cache.balance.total - cache.balance.unlocked];
    values.extend(cache.accounts.iter().flat_map(|a| [a.balance.total, a.balance.unlocked]));
    values.extend(cache.history.iter().flat_map(|e| [e.amount, e.amount + e.fee, e.fee]));
    values.extend(cache.addresses.iter().map(|a| a.received));
    values.extend(cache.maturing.iter().map(|m| m.amount));
    values.retain(|v| *v > 0);

    values.into_iter().flat_map(|v| [digits(v), amount::format_short(v, 4), amount::format(v), v.to_string()]).filter(|s| s.contains('.') || s.len() > 8).collect()
}

fn leaks(seen: &[Seen], secrets: &[String]) -> Vec<String> {
    let holds = |text: &str, secret: &String| text.split(|c: char| !c.is_ascii_digit() && c != '.' && c != ',').any(|part| part.trim_matches(['.', ',']) == secret);

    seen.iter().filter(|s| secrets.iter().any(|secret| holds(&s.text, secret))).map(|s| s.text.clone()).collect()
}

fn raw() -> String {
    "not enough funds (inputs 12783700000000, outputs 1, necessary_fee Some(30620000))".into()
}

fn failures() -> Vec<TransferError> {
    vec![
        TransferError::Funds { available: "12.7837".into(), needed: "12.9".into() },
        TransferError::TooManyInputs,
        TransferError::Zero,
        TransferError::ViewOnly,
        TransferError::Password,
        TransferError::Rejected("double spend".into()),
        TransferError::Node("timed out".into()),
        TransferError::Unclear,
        TransferError::Save("Couldn't save the wallet: disk full.".into()),
        TransferError::Build(raw()),
        TransferError::Build("transaction amounts exceed u64::MAX (in 12783700000000, out 1)".into()),
    ]
}

fn all_states() -> Vec<Status> {
    let base = || status(TIP + 1);
    let broken = || Some("Couldn't read a block: the chain changed while syncing".to_string());

    vec![
        Status { conn: Conn::Connecting, progress: Progress::default(), ..base() },
        Status { conn: Conn::Offline("Couldn't reach the node: timed out".into()), ..base() },
        Status { error: broken(), ..base() },
        Status { syncing: true, ..status(3_627_500) },
        Status { busy: true, ..base() },
    ]
}

fn dialogs() -> Vec<(&'static str, Modal)> {
    let oops = || Some("Wrong password.".to_string());
    let shown = || Some(vec![("Private view key".to_string(), "ab".repeat(32).into())]);

    vec![
        ("phrase", Modal::reveal(Secret::Seed)),
        ("phrase failed", Modal::Reveal { what: Secret::Seed, password: String::new(), shown: None, error: oops() }),
        ("keys shown", Modal::Reveal { what: Secret::Keys, password: String::new(), shown: shown(), error: None }),
        ("rename", Modal::Rename { name: "Everyday".into() }),
        ("icon", Modal::Icon),
        ("password", Modal::Password { old: String::new(), new: String::new(), confirm: String::new(), error: oops(), done: false }),
        ("password done", Modal::Password { old: String::new(), new: String::new(), confirm: String::new(), error: None, done: true }),
        ("rescan", Modal::Rescan { height: "x".into(), error: Some("Enter a block number.".into()) }),
        ("remove", Modal::Remove { password: String::new(), sure: true, last: false, error: oops() }),
        ("remove last", Modal::Remove { password: "x".into(), sure: true, last: true, error: None }),
        ("account", Modal::NewAccount { label: "Business".into() }),
    ]
}

type Setup = (&'static str, fn(&mut Rig));

const MONEY: [Setup; 14] = [
    ("overview", |r| r.demo.page(Sub::Overview)),
    ("history", |r| r.demo.page(Sub::History)),
    ("sent entry", |r| {
        r.demo.page(Sub::History);
        r.page().history.picked = Some(hash(3));
    }),
    ("received entry", |r| {
        r.demo.page(Sub::History);
        r.page().history.picked = Some(hash(4));
    }),
    ("receive", |r| r.demo.page(Sub::Receive)),
    ("wallet", |r| r.demo.page(Sub::Manage)),
    ("rename", |r| {
        r.demo.page(Sub::Manage);
        r.page().modal = Some(Modal::Rename { name: "Everyday".into() });
    }),
    ("keys", |r| {
        r.demo.page(Sub::Manage);
        r.page().modal = Some(Modal::reveal(Secret::Keys));
    }),
    ("remove", |r| r.demo.remove(true)),
    ("send form", |r| {
        r.demo.page(Sub::Send);
        let account = r.page().account;
        r.page().send = SendFlow::new(account, "mainnet");
    }),
    ("too much", |r| {
        r.demo.page(Sub::Send);
        r.page().send.reply(Reply::Prepared(Err(failures().remove(0))));
    }),
    ("send everything", |r| r.demo.send_all()),
    ("sent everything", |r| {
        r.demo.send_all();
        r.page().send.jump(Step::Done);
    }),
    ("sending everything", |r| {
        r.demo.send_all();
        r.page().send.jump(Step::Sending);
    }),
];

#[test]
fn hidden_amounts_stay_hidden() {
    let mut rig = Rig::new("hidden");
    rig.demo.page(Sub::Overview);
    rig.settle();
    let secrets = secrets(rig.page());
    assert!(secrets.len() > 20);

    for size in [LARGE, SMALL, LEAST] {
        rig.size = size;
        for (name, setup) in MONEY {
            setup(&mut rig);
            rig.demo.app.cx.settings.hide_balance = false;
            let open = leaks(&rig.settle(), &secrets);
            assert!(!open.is_empty(), "{name} shows no amounts even when visible");

            setup(&mut rig);
            rig.demo.app.cx.settings.hide_balance = true;
            let found = leaks(&rig.settle(), &secrets);
            assert!(found.is_empty(), "{name} at {size:?} leaks {found:?}");
        }

        for active in [Active::Home, Active::Settings, Active::Wallet(2), Active::Wallet(3)] {
            rig.demo.app.active = active;
            let found = leaks(&rig.settle(), &secrets);
            assert!(found.is_empty(), "{active:?} at {size:?} leaks {found:?}");
        }
    }
}

fn check(rig: &mut Rig, name: &str, secrets: &[String]) {
    let found = leaks(&rig.settle(), secrets);
    assert!(found.is_empty(), "{name} at {:?} leaks {found:?}", rig.size);
}

fn hidden(name: &str) -> (Rig, Vec<String>) {
    let mut rig = Rig::new(name);
    rig.demo.page(Sub::Overview);
    rig.settle();
    let secrets = secrets(rig.page());
    rig.demo.app.cx.settings.hide_balance = true;

    (rig, secrets)
}

#[test]
fn errors_and_dialogs_keep_amounts_hidden() {
    let (mut rig, secrets) = hidden("errors");
    for size in [LARGE, SMALL, LEAST] {
        rig.size = size;
        for err in failures() {
            let text = err.to_string();
            rig.demo.send_all();
            rig.page().send.reply(Reply::Prepared(Err(err)));
            check(&mut rig, &text, &secrets);
        }

        for text in failures().iter().filter(|e| !matches!(e, TransferError::Build(_) | TransferError::Funds { .. })).map(|e| e.to_string()) {
            rig.demo.send_all();
            rig.page().send.reply(Reply::Submitted(Err(text.clone())));
            check(&mut rig, &text, &secrets);
        }

        for (name, modal) in dialogs() {
            rig.demo.page(Sub::Manage);
            rig.page().modal = Some(modal);
            check(&mut rig, name, &secrets);
        }

        rig.page().modal = None;
        for state in all_states() {
            rig.page().session.as_ref().unwrap().set(state);
            for sub in [Sub::Overview, Sub::History, Sub::Send, Sub::Receive, Sub::Manage] {
                rig.demo.page(sub);
                check(&mut rig, "connection state", &secrets);
            }
        }

        rig.page().session.as_ref().unwrap().set(status(TIP + 1));
    }
}

#[test]
fn tooltips_keep_amounts_hidden() {
    let (mut rig, secrets) = hidden("tips");
    rig.ctx.all_styles_mut(|s| s.interaction.tooltip_delay = 0.0);
    let mut tips = 0;
    for sub in [Sub::Overview, Sub::History, Sub::Send, Sub::Receive, Sub::Manage] {
        rig.demo.page(sub);
        let plain = rig.settle().len();
        for spot in (0..800).step_by(16).flat_map(|y| (0..1280).step_by(20).map(move |x| pos2(x as f32, y as f32))) {
            rig.frame(vec![Event::PointerMoved(spot)]);
            let seen = rig.frame(Vec::new());
            tips += (seen.len() > plain) as u32;
            let found = leaks(&seen, &secrets);
            assert!(found.is_empty(), "hover at {spot:?} leaks {found:?}");
        }
    }

    assert!(tips > 0, "no tooltip ever showed");
}

fn removal(rig: &mut Rig) -> (String, bool, bool) {
    match &rig.page().modal {
        Some(Modal::Remove { password, sure, last, .. }) => (password.clone(), *sure, *last),
        _ => panic!("the removal dialog is closed"),
    }
}

fn click(rig: &mut Rig, text: &str) {
    let seen = rig.settle();
    let spot = seen.iter().rev().find(|s| s.text == text).unwrap_or_else(|| panic!("no {text}")).rect.center();
    let press = |pressed| Event::PointerButton { pos: spot, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    rig.frame(vec![Event::PointerMoved(spot)]);
    rig.frame(vec![press(true)]);
    rig.frame(vec![press(false)]);
    rig.settle();
}

fn open_removal(rig: &mut Rig, password: &str) {
    rig.demo.page(Sub::Manage);
    rig.page().modal = None;
    click(rig, "Remove wallet\u{2026}");
    assert_eq!(removal(rig), (String::new(), false, false), "the dialog starts empty each time");
    rig.frame(vec![Event::Text(password.into())]);
    rig.settle();
}

fn finish_check(rig: &mut Rig) {
    click(rig, "Continue");
    for _ in 0..200 {
        if rig.page().job.is_none() {
            break;
        }

        std::thread::sleep(std::time::Duration::from_millis(20));
        rig.frame(Vec::new());
    }

    rig.settle();
}

#[test]
fn removal_can_be_cancelled_at_both_stages() {
    let mut rig = Rig::new("cancel");
    rig.demo.page(Sub::Manage);
    let path = rig.page().path.clone();
    let before = std::fs::read(&path).unwrap();
    let box_text = "I have this wallet's recovery phrase";
    let leave: [(&str, fn(&mut Rig)); 2] = [("button", back_out), ("escape", |r| drop(r.press(Key::Escape)))];
    for (how, leave) in leave {
        open_removal(&mut rig, PASSWORD);
        finish_check(&mut rig);
        assert!(!removal(&mut rig).2, "the box must be ticked first");
        leave(&mut rig);
        assert!(rig.page().modal.is_none(), "stage one, {how}");

        open_removal(&mut rig, "wrong password");
        click(&mut rig, box_text);
        finish_check(&mut rig);
        assert!(!removal(&mut rig).2, "a wrong password stays on stage one");
        leave(&mut rig);
        assert!(rig.page().modal.is_none());

        open_removal(&mut rig, PASSWORD);
        click(&mut rig, box_text);
        finish_check(&mut rig);
        assert!(removal(&mut rig).2, "stage two opens");
        assert_eq!(std::fs::read(&path).unwrap(), before);
        leave(&mut rig);
        assert!(rig.page().modal.is_none(), "stage two, {how}");
        assert!(rig.page().session.is_some() && rig.page().job.is_none());
        assert_eq!(std::fs::read(&path).unwrap(), before, "the file is untouched");
    }

    open_removal(&mut rig, PASSWORD);
    click(&mut rig, box_text);
    finish_check(&mut rig);
    rig.press(Key::Enter);
    assert!(rig.page().modal.is_none(), "Enter keeps the wallet");

    open_removal(&mut rig, PASSWORD);
    click(&mut rig, box_text);
    finish_check(&mut rig);
    rig.page().lock(None);
    rig.settle();
    assert!(rig.page().modal.is_none(), "locking drops the dialog");
    assert!(Wallet::open(&path, PASSWORD).is_ok(), "the wallet still opens");
}

fn back_out(rig: &mut Rig) {
    let last = removal(rig).2;
    click(rig, pick(last, "Keep wallet", "Cancel"));
}

#[test]
fn payment_controls_fit_small_windows() {
    let mut rig = Rig::new("controls");
    let long = "Output selection failed because the node answered with something unexpected. ".repeat(2);
    for size in [LARGE, SMALL, LEAST, SHALLOW, TINY] {
        for failed in [false, true] {
            rig.size = size;
            rig.demo.send(Some(FEE));
            if failed {
                rig.page().send.reply(Reply::Submitted(Err(long.clone())));
            }

            let seen = rig.settle();
            for start in ["Send 1.5|Send payment", "Back", "Cancel"] {
                let hit = seen.iter().any(|s| s.visible && start.split('|').any(|p| s.text.starts_with(p)));
                assert!(hit, "{start} is out of view at {size:?}, failed {failed}");
            }
        }

        rig.demo.send(None);
        rig.page().send = SendFlow::new(0, "mainnet");
        let seen = rig.settle();
        assert!(seen.iter().any(|s| s.visible && s.text == "Review payment"), "Review payment is out of view at {size:?}");
    }
}

#[test]
fn tab_key_never_lands_out_of_sight() {
    let mut rig = Rig::new("tab");
    for size in [LARGE, SMALL, LEAST] {
        for idx in 0..SCENES.len() {
            rig.size = size;
            rig.demo.scene = idx;
            let ctx = rig.ctx.clone();
            rig.demo.set(&ctx);
            rig.settle();
            let mut stops = std::collections::HashSet::new();
            for _ in 0..70 {
                rig.press(Key::Tab);
                let Some(id) = rig.ctx.memory(|m| m.focused()) else { continue };
                let Some(resp) = rig.ctx.read_response(id) else { continue };
                stops.insert(id);
                let screen = Rect::from_min_size(pos2(0.0, 0.0), size).expand(1.0);
                assert!(screen.contains(resp.rect.center()), "{} at {size:?}: focus at {:?}", SCENES[idx].0, resp.rect);
                let shown = resp.interact_rect.width() > 0.0 && resp.interact_rect.height() >= resp.rect.height().min(20.0) * 0.8;
                assert!(shown, "{} at {size:?}: focus is clipped at {:?}", SCENES[idx].0, resp.rect);
            }

            let least = pick(SCENES[idx].0.contains("-phrase-"), 1, 2);
            assert!(stops.len() >= least, "{} has {} keyboard stops", SCENES[idx].0, stops.len());
        }
    }
}

fn paste(rig: &mut Rig, text: &str) -> Vec<Seen> {
    rig.demo.wizard(true, 0);
    rig.demo.app.home.wizard().unwrap().form.words.clear();
    rig.settle();
    rig.frame(vec![Event::Paste(text.into())]);
    rig.settle();
    click(rig, "Continue");

    rig.settle()
}

#[test]
fn pasted_phrases_are_accepted() {
    let mut rig = Rig::new("paste");
    let german = "Kaliber Gabelung Tapir Liveband Favorit Specht Enklave Nabel\nJupiter Foliant Chronik nisten l\u{f6}ten Vase Aussage Rekord\nYeti Gesetz Eleganz Alraune K\u{fc}nstler Almweide Jahr Kastanie Almweide";
    let spanish = "eje fin parte c\u{e9}lebre tab\u{fa} pesta\u{f1}a lienzo puma prisi\u{f3}n hora regalo lengua existir l\u{e1}piz lote sonoro";
    let japanese = "うちあわせ　ちつじょ　つごう　しはい　けんこう　とおる　てみやげ　はんとし　たんとう　といれ　おさない　おさえる　むかう　ぬぐう　なふだ　せまる";
    for phrase in [german, spanish, japanese, &german.to_lowercase()] {
        assert!(paste(&mut rig, phrase).iter().any(|s| s.text == "Name the wallet"), "{phrase}");
    }

    let seen = paste(&mut rig, &spanish.replace("puma", "hora"));
    assert!(seen.iter().any(|s| s.text.starts_with("That recovery phrase isn't valid")));
}

#[test]
fn phrases_show_composed_words() {
    let mut rig = Rig::new("glyphs");
    let cases = [
        ("亂 挖 斤 柄", "亂"),
        ("\u{1100}\u{1161}\u{11a8}\u{1109}\u{1161} \u{1102}\u{1161}\u{1106}\u{116e}", "각사"),
        ("\u{304f}\u{3099}\u{3093}\u{3066}", "ぐんて"),
        ("l\u{6f}\u{308}ten Vase", "löten"),
    ];
    for (words, shown) in cases {
        rig.demo.page(Sub::Manage);
        rig.page().modal = Some(Modal::Reveal { what: Secret::Seed, password: String::new(), shown: Some(vec![("Recovery phrase".into(), words.to_string().into())]), error: None });
        assert!(rig.settle().iter().any(|s| s.text == shown && s.visible), "{words}");
    }
}

#[test]
fn suggested_word_needs_a_choice() {
    let mut rig = Rig::new("words");
    rig.demo.wizard(true, 0);
    rig.demo.app.home.wizard().unwrap().form.words.clear();
    rig.settle();
    rig.frame(vec![Event::Text("aba".into())]);
    let seen = rig.settle();
    assert!(seen.iter().any(|s| s.text == "abandon"));
    let word = |rig: &mut Rig, idx: usize| rig.demo.app.home.wizard().unwrap().form.words[idx].to_string();

    rig.press(Key::Tab);
    assert_eq!(word(&mut rig, 0), "aba");
    rig.frame(vec![Event::Text("act".into())]);
    rig.settle();
    rig.press(Key::ArrowDown);
    rig.press(Key::Enter);
    assert_eq!(word(&mut rig, 1), "action");
    rig.frame(vec![Event::Text("dan".into())]);
    let seen = rig.settle();
    let spot = seen.iter().find(|s| s.text == "dance").expect("suggestion").rect.center();
    let click = |pressed| Event::PointerButton { pos: spot, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    rig.frame(vec![Event::PointerMoved(spot)]);
    rig.frame(vec![click(true)]);
    rig.frame(vec![click(false)]);
    rig.settle();
    assert_eq!(word(&mut rig, 2), "dance");
    rig.frame(vec![Event::Text("zo".into())]);
    rig.settle();
    assert_eq!(word(&mut rig, 3), "zo");

    rig.demo.app.home.wizard().unwrap().suggest = false;
    assert!(!rig.settle().iter().any(|s| s.text == "zone"));
}

const LONG_NAME: &str = "Haushaltskasse für die Renovierung 2027 – Familie Øster-Ægidius 家族の貯金";
const LONG_LABEL: &str = "Сбережения на ремонт крыши и окон в загородном доме — 第二期付款, very long note";

fn stretch(rig: &mut Rig) {
    let page = rig.page();
    page.name = LONG_NAME.into();
    let Some(session) = &page.session else { return };
    let mut guard = session.wallet.lock().unwrap();
    for acct in guard.state.accounts.iter_mut() {
        acct.label = format!("{LONG_LABEL} {}", acct.labels.len());
        for label in acct.labels.iter_mut().skip(1) {
            *label = LONG_LABEL.into();
        }
    }

    for info in guard.state.txs.values_mut() {
        info.note = LONG_LABEL.into();
    }
}

fn swell(rig: &mut Rig) {
    if rig.demo.app.tabs.is_empty() || rig.page().cache.history.is_empty() {
        return;
    }

    let cache = &mut rig.page().cache;
    cache.balance.unlocked = u64::MAX / 2;
    cache.balance.total = u64::MAX;
    let first = cache.history[0].clone();
    for idx in 0..3000u32 {
        let mut entry = first.clone();
        entry.hash[..4].copy_from_slice(&idx.to_le_bytes());
        entry.amount = u64::MAX / 3 + idx as u64;
        cache.history.push(entry);
    }
}

const OVERLAYS: [&str; 7] = ["icon", "accent", "remove", "restored", "suggestions", "phrase-", "long-names"];

fn clashes(seen: &[Seen], size: Vec2) -> Vec<String> {
    let screen = Rect::from_min_size(pos2(0.0, 0.0), size).expand(1.0);
    let shown: Vec<&Seen> = seen.iter().filter(|s| s.visible && !s.text.trim().is_empty()).collect();
    let mut found: Vec<String> = shown.iter().filter(|s| !screen.contains_rect(s.rect)).map(|s| format!("off screen: {}", s.text)).collect();
    for (idx, a) in shown.iter().enumerate() {
        let hits = shown[idx + 1..].iter().filter(|b| a.rect.intersect(b.rect).area() > 6.0);
        found.extend(hits.map(|b| format!("{:?} overlaps {:?}", a.text, b.text)));
    }

    found
}

#[test]
fn extreme_inputs_stay_readable() {
    let mut rig = Rig::new("extreme");
    rig.demo.page(Sub::Overview);
    rig.settle();
    stretch(&mut rig);
    let mut problems = Vec::new();
    let (mut huge, mut named) = (false, false);
    for size in [LARGE, SMALL, LEAST] {
        for idx in 0..SCENES.len() {
            rig.size = size;
            rig.demo.scene = idx;
            let ctx = rig.ctx.clone();
            rig.demo.set(&ctx);
            rig.settle();
            swell(&mut rig);
            let seen = rig.settle();
            huge |= seen.iter().any(|s| s.text.contains(&digits(u64::MAX / 2)[..7]));
            named |= seen.iter().any(|s| s.text.starts_with("Haushaltskasse") || s.text.starts_with("Сбережения"));
            let layered = OVERLAYS.iter().any(|o| SCENES[idx].0.contains(o));
            let found = clashes(&seen, size).into_iter().filter(|p| !layered || p.starts_with("off screen"));
            problems.extend(found.map(|p| format!("{} at {size:?}: {p}", SCENES[idx].0)));
        }
    }

    problems.dedup();
    assert!(huge && named, "the extreme values never reached the screen");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

const PRESSABLE: [egui::Role; 6] = [egui::Role::Button, egui::Role::Link, egui::Role::CheckBox, egui::Role::RadioButton, egui::Role::Tab, egui::Role::Row];

#[test]
fn screen_readers_hear_names_but_no_secrets() {
    let (mut rig, secrets) = hidden("speech");
    let mut nameless = Vec::new();
    let mut leaked = Vec::new();
    let (mut tabs, mut spoken_words) = (false, false);
    for idx in 0..SCENES.len() {
        rig.demo.scene = idx;
        let ctx = rig.ctx.clone();
        rig.demo.set(&ctx);
        rig.demo.app.cx.settings.hide_balance = true;
        rig.settle();
        let words = phrase_words(&mut rig);
        let heard = std::mem::take(&mut rig.heard);
        let unnamed = heard.iter().filter(|h| PRESSABLE.contains(&h.role) && h.label.as_deref().unwrap_or("").trim().is_empty());
        nameless.extend(unnamed.map(|h| format!("{} {:?}", SCENES[idx].0, h.role)));
        let said: Vec<String> = heard.iter().flat_map(|h| [h.label.clone(), h.value.clone()]).flatten().collect();
        tabs |= said.iter().any(|t| t == "Overview");
        spoken_words |= words.len() > 12 && SCENES[idx].0.contains("phrase");
        let open = said.iter().filter(|t| secrets.iter().any(|s| t.contains(s.as_str())) || words.iter().any(|w| t.split_whitespace().any(|p| p == w) || (w.len() > 20 && t.contains(w.as_str()))));
        leaked.extend(open.map(|t| format!("{}: {t}", SCENES[idx].0)));
    }

    assert!(tabs, "never heard the sidebar");
    assert!(spoken_words, "never saw a phrase");
    assert!(tabs && spoken_words, "the check never saw the sidebar or a phrase");
    assert!(nameless.is_empty(), "controls without a name: {nameless:?}");
    assert!(leaked.is_empty(), "spoken secrets: {leaked:?}");
}

fn phrase_words(rig: &mut Rig) -> Vec<String> {
    let mut words = Vec::new();
    let Some(tab) = rig.demo.app.tabs.first() else { return words };
    if let Some(Modal::Reveal { shown: Some(list), .. }) = &tab.page.modal {
        words.extend(list.iter().flat_map(|(_, v)| v.split_whitespace().map(str::to_string).collect::<Vec<_>>()));
    }

    if let Some(session) = tab.page.session.as_ref() {
        let guard = session.wallet.lock().unwrap();
        words.extend(guard.keys.spend_hex().map(|k| k.to_string()));
        words.push(guard.keys.view_hex().to_string());
    }

    words
}

fn tab_to(rig: &mut Rig, label: &str) -> bool {
    for _ in 0..60 {
        rig.press(Key::Tab);
        if rig.focus.as_deref() == Some(label) {
            return true;
        }
    }

    false
}

#[test]
fn dialogs_work_from_the_keyboard() {
    let mut rig = Rig::new("keys");
    rig.demo.page(Sub::Manage);
    rig.settle();
    for opener in ["Rename", "Change", "Rescan", "Remove wallet\u{2026}"] {
        assert!(tab_to(&mut rig, opener), "can't reach {opener} with Tab");
        rig.press(Key::Enter);
        assert!(rig.page().modal.is_some(), "{opener} didn't open with Enter");
        rig.press(Key::Escape);
        assert!(rig.page().modal.is_none(), "{opener} dialog didn't close with Escape");
        assert_eq!(rig.focus.as_deref(), Some(opener), "focus didn't go back to {opener}");
    }
}

#[test]
fn resizing_during_review_keeps_the_payment() {
    let mut rig = Rig::new("resize");
    rig.demo.scene = SCENES.iter().position(|s| s.0 == "12-confirm").unwrap();
    let ctx = rig.ctx.clone();
    rig.demo.set(&ctx);
    rig.settle();
    *rig.page().send.typed() = "typed so far".into();
    for size in [LARGE, LEAST, SMALL, LARGE] {
        rig.size = size;
        let seen = rig.settle();
        assert!(rig.page().send.reviewing(), "left the review at {size:?}");
        assert_eq!(rig.page().send.typed(), "typed so far", "{size:?}");
        let warned = seen.iter().any(|s| s.visible && s.text.starts_with("Check every group"));
        assert!(warned, "the warning is out of sight at {size:?}");
    }
}
