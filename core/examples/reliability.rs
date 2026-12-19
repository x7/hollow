use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hollow_core::amount::{self, UNIT};
use hollow_core::node::Node;
use hollow_core::send::{self, Draft, Prepared, Priority, TransferError};
use hollow_core::state::{Balance, Hash};
use hollow_core::sync::{Shared, SyncError, Syncer};
use hollow_core::wallet::{Restore, Wallet};
use hollow_core::{Network, keys};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const PASSWORD: &str = "test password";
const PROXY: &str = "127.0.0.1:28082";
const GRACE: u64 = 21 * 60;

const PASS: u32 = 0;
const SWALLOW_REPLY: u32 = 1;
const SWALLOW_REQUEST: u32 = 2;
const CUT_REPLY: u32 = 3;
const REFUSE: u32 = 4;
const REFUSAL: &str = r#"{"status":"Failed","reason":"double spend","double_spend":true,"fee_too_low":false,"invalid_input":false,"invalid_output":false,"low_mixin":false,"not_relayed":false,"overspend":false,"too_big":false,"too_few_outputs":false}"#;

#[derive(Default)]
struct Faults {
    send: AtomicU32,
    delay_ms: AtomicU64,
    cut_after: AtomicU32,
}

struct Rig {
    home: PathBuf,
    url: String,
    node: Node,
    faults: Arc<Faults>,
    miner: String,
}

struct Holder {
    wallet: Shared,
    syncer: Syncer,
}

impl Holder {
    fn new(wallet: Wallet) -> Holder {
        Holder { wallet: Arc::new(Mutex::new(wallet)), syncer: Syncer::new() }
    }

    async fn sync(&mut self, node: &Node) -> Result<bool, SyncError> {
        self.syncer.run(node, &self.wallet, &|_| {}).await
    }

    fn balance(&self, account: u32) -> Balance {
        self.wallet.lock().unwrap().state.balance(account)
    }

    fn address(&self, account: u32, index: u32) -> String {
        let mut guard = self.wallet.lock().unwrap();
        while guard.state.accounts.len() <= account as usize {
            guard.new_account("Side");
        }

        while guard.state.issued(account) <= index {
            guard.new_address(account, "");
        }

        guard.keys.address(account, index).to_string()
    }

    fn path(&self) -> PathBuf {
        self.wallet.lock().unwrap().path().to_path_buf()
    }

    fn pending(&self) -> usize {
        self.wallet.lock().unwrap().state.history(0).iter().filter(|e| e.pending()).count()
    }

    fn print(&self) -> (Balance, BTreeSet<Hash>, usize) {
        let guard = self.wallet.lock().unwrap();

        (guard.state.balance(0), guard.state.outputs.iter().map(|o| o.key).collect(), guard.state.history(0).len())
    }
}

impl Rig {
    async fn rpc(&self, route: &str, body: serde_json::Value) -> serde_json::Value {
        let resp = reqwest::Client::new().post(format!("{}/{route}", self.url)).json(&body).send().await.expect("rpc");

        resp.json().await.expect("json")
    }

    async fn mine(&self, blocks: u64) {
        let params = serde_json::json!({ "amount_of_blocks": blocks, "wallet_address": self.miner });
        let res = self.rpc("json_rpc", serde_json::json!({ "jsonrpc": "2.0", "id": 0, "method": "generateblocks", "params": params })).await;
        assert!(res.get("error").is_none(), "mining failed: {res}");
    }

    async fn pop(&self, blocks: u64) {
        let res = self.rpc("pop_blocks", serde_json::json!({ "nblocks": blocks })).await;
        assert_eq!(res["status"], "OK");
    }

    fn create(&self, name: &str) -> Holder {
        let (wallet, _) = Wallet::create(&self.home, name, PASSWORD, Network::Mainnet, Restore::Fresh, Some(1)).expect("wallet");

        Holder::new(wallet)
    }

    fn fault(&self, kind: u32) {
        self.faults.send.store(kind, Ordering::SeqCst);
    }

    fn child(&self, args: &[&str]) -> std::process::Child {
        let exe = std::env::current_exe().expect("exe");

        Command::new(exe).args(args).stdout(Stdio::null()).spawn().expect("child")
    }
}

fn reopen(path: &Path) -> Holder {
    Holder::new(Wallet::open(path, PASSWORD).expect("wallet opens after a crash"))
}

fn draft(to: &[(String, u64)], sweep: bool) -> Draft {
    let to = to.iter().map(|(a, v)| (keys::parse_address(Network::Mainnet, a).unwrap(), *v)).collect();

    Draft { to, sweep, priority: Priority::Normal, account: 0 }
}

async fn pay(node: &Node, from: &Holder, draft: Draft) -> Result<Prepared, TransferError> {
    pay_with(node, from, draft, PASSWORD).await
}

async fn pay_with(node: &Node, from: &Holder, draft: Draft, password: &str) -> Result<Prepared, TransferError> {
    let prepared = send::prepare(node, &from.wallet, draft).await?;
    send::submit(node, &from.wallet, prepared.clone(), password).await?;

    Ok(prepared)
}

async fn serve(listener: TcpListener, url: String, faults: Arc<Faults>) {
    let client = reqwest::Client::new();
    loop {
        let (stream, _) = listener.accept().await.expect("accept");
        tokio::spawn(relay(stream, url.clone(), client.clone(), faults.clone()));
    }
}

async fn request(stream: &mut TcpStream) -> Option<(String, Vec<u8>)> {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.push(stream.read_u8().await.ok()?);
    }

    let text = String::from_utf8(head).ok()?.to_lowercase();
    let len = text.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse().ok()).unwrap_or(0);
    let mut body = vec![0u8; len];
    stream.read_exact(&mut body).await.ok()?;

    Some((text.split(' ').nth(1)?.to_string(), body))
}

async fn relay(mut stream: TcpStream, url: String, client: reqwest::Client, faults: Arc<Faults>) -> Option<()> {
    loop {
        let (route, body) = request(&mut stream).await?;
        let fault = match route.contains("send_raw_transaction") {
            true => faults.send.load(Ordering::SeqCst),
            false => PASS,
        };
        if fault == SWALLOW_REQUEST {
            std::future::pending::<()>().await;
        }

        if fault == REFUSE {
            stream.write_all(format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n{REFUSAL}", REFUSAL.len()).as_bytes()).await.ok()?;
            continue;
        }

        if faults.cut_after.load(Ordering::SeqCst) > 0 && faults.cut_after.fetch_sub(1, Ordering::SeqCst) == 1 {
            faults.cut_after.store(1, Ordering::SeqCst);
            return None;
        }

        tokio::time::sleep(Duration::from_millis(faults.delay_ms.load(Ordering::SeqCst))).await;
        let reply = client.post(format!("{url}{route}")).body(body).send().await.ok()?.bytes().await.ok()?;
        if fault == SWALLOW_REPLY {
            std::future::pending::<()>().await;
        }

        if fault == CUT_REPLY {
            return None;
        }

        stream.write_all(format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n", reply.len()).as_bytes()).await.ok()?;
        stream.write_all(&reply).await.ok()?;
    }
}

async fn send_all(rig: &Rig, alice: &mut Holder) {
    let mut bob = rig.create("Bob");
    let mut carol = rig.create("Carol");
    let sizes = [UNIT / 1000, UNIT / 7, UNIT, 5 * UNIT / 2, 11 * UNIT, 123_456_789, 37 * UNIT / 10];
    let mut due = 0;
    for (idx, size) in sizes.into_iter().enumerate() {
        pay(&rig.node, alice, draft(&[(bob.address(0, idx as u32 % 4), size)], false)).await.expect("payment");
        due += size;
        rig.mine(2).await;
        alice.sync(&rig.node).await.unwrap();
    }

    let twice = [(bob.address(0, 5), UNIT / 4), (bob.address(0, 5), UNIT / 3), (bob.address(1, 0), 2 * UNIT)];
    pay(&rig.node, alice, draft(&twice, false)).await.expect("split payment");
    due += UNIT / 4 + UNIT / 3;
    rig.mine(10).await;
    alice.sync(&rig.node).await.unwrap();

    pay(&rig.node, alice, draft(&[(bob.address(0, 0), UNIT / 2)], false)).await.expect("late payment");
    rig.mine(3).await;
    alice.sync(&rig.node).await.unwrap();
    bob.sync(&rig.node).await.unwrap();
    let before = bob.balance(0);
    assert_eq!(before.unlocked, due, "confirmed payments");
    assert_eq!(before.total, due + UNIT / 2, "one payment still locked");

    let plan = draft(&[(carol.address(0, 3), 0)], true);
    let prepared = send::prepare(&rig.node, &bob.wallet, plan.clone()).await.expect("send all");
    assert_eq!(prepared.inputs.len(), 9, "every confirmed payment is used");
    assert_eq!(prepared.amount + prepared.fee, due);
    assert_eq!(prepared.change, 0);
    assert!(matches!(send::submit(&rig.node, &bob.wallet, prepared.clone(), "nope").await, Err(TransferError::Password)));
    assert_eq!(bob.balance(0), before, "a wrong password changes nothing");

    send::submit(&rig.node, &bob.wallet, prepared.clone(), PASSWORD).await.expect("send all goes out");
    assert_eq!(bob.balance(0), Balance { total: UNIT / 2, unlocked: 0 });
    assert_eq!(bob.balance(1).total, 2 * UNIT, "the other account is untouched");
    assert!(matches!(send::prepare(&rig.node, &bob.wallet, plan).await, Err(TransferError::Funds { .. })));

    rig.mine(11).await;
    bob.sync(&rig.node).await.unwrap();
    carol.sync(&rig.node).await.unwrap();
    alice.sync(&rig.node).await.unwrap();
    assert_eq!(carol.balance(0), Balance { total: prepared.amount, unlocked: prepared.amount });
    assert_eq!(bob.balance(0), Balance { total: UNIT / 2, unlocked: UNIT / 2 });
    println!("send all: 9 confirmed payments, {} sent, {} fee, locked payment and second account untouched", amount::format(prepared.amount), amount::format(prepared.fee));
}

async fn many_coins(rig: &Rig, alice: &mut Holder) {
    let mut dora = rig.create("Dora");
    let mut left = 61;
    while left > 0 {
        let now = left.min(15);
        let to: Vec<(String, u64)> = (0..now).map(|i| (dora.address(0, i), UNIT / 10)).collect();
        pay(&rig.node, alice, draft(&to, false)).await.expect("small payments");
        left -= now;
        rig.mine(1).await;
        alice.sync(&rig.node).await.unwrap();
    }

    rig.mine(10).await;
    alice.sync(&rig.node).await.unwrap();
    dora.sync(&rig.node).await.unwrap();
    assert_eq!(dora.balance(0).unlocked, 61 * UNIT / 10);
    let home = alice.address(0, 0);
    let all = draft(&[(home.clone(), 0)], true);
    assert!(matches!(send::prepare(&rig.node, &dora.wallet, all.clone()).await, Err(TransferError::TooManyInputs)));

    dora.wallet.lock().unwrap().state.outputs[0].frozen = true;
    let prepared = send::prepare(&rig.node, &dora.wallet, all).await.expect("60 coins");
    assert_eq!(prepared.inputs.len(), 60);
    send::submit(&rig.node, &dora.wallet, prepared, PASSWORD).await.expect("the node takes 60 coins");
    rig.mine(1).await;
    dora.sync(&rig.node).await.unwrap();
    alice.sync(&rig.node).await.unwrap();
    assert_eq!(dora.balance(0).total, UNIT / 10);
    println!("send all: 60 coins go out in one transaction, 61 are refused with a clear error");
}

async fn interrupted_sync(rig: &Rig, alice: &mut Holder) {
    alice.sync(&rig.node).await.unwrap();
    let want = alice.print();
    let slow = Node::connect(&format!("http://{PROXY}"), None).await.expect("proxy");
    let path = alice.path();
    let copy = |name: &str| {
        let to = path.with_file_name(format!("{name}.hollow"));
        let mut wallet = Wallet::open(&path, PASSWORD).unwrap();
        wallet.state.reset_scan(1);
        std::fs::write(&to, wallet.encode(&wallet.state)).unwrap();

        to
    };

    rig.faults.delay_ms.store(15, Ordering::SeqCst);
    let mut cancelled = reopen(&copy("cancelled"));
    let mut stops = 0;
    for round in 1..=40u64 {
        let done = tokio::time::timeout(Duration::from_millis(round * 13 % 170), cancelled.sync(&slow)).await;
        stops += done.is_err() as u32;
    }

    cancelled.sync(&slow).await.unwrap();
    assert_eq!(cancelled.print(), want, "cancelled sync");

    let mut dropped = reopen(&copy("dropped"));
    let mut errors = 0;
    for cut in 1..=12 {
        rig.faults.cut_after.store(cut, Ordering::SeqCst);
        errors += tokio::time::timeout(Duration::from_secs(20), dropped.sync(&slow)).await.map_or(1, |r| r.is_err() as u32);
        rig.faults.cut_after.store(0, Ordering::SeqCst);
    }

    dropped.sync(&slow).await.unwrap();
    assert_eq!(dropped.print(), want, "sync over a failing connection");

    let killed = copy("killed");
    let target = killed.to_str().unwrap();
    for round in 0..15u64 {
        let mut child = rig.child(&["child-sync", target]);
        tokio::time::sleep(Duration::from_millis(200 + round * 97 % 900)).await;
        child.kill().unwrap();
        child.wait().unwrap();
        reopen(&killed);
    }

    let mut killed = reopen(&killed);
    killed.sync(&slow).await.unwrap();
    assert_eq!(killed.print(), want, "sync after crashes");
    rig.faults.delay_ms.store(0, Ordering::SeqCst);
    println!("sync: {stops} cancellations, {errors} lost connections and 15 kills, same balance, coins and history each time");
}

async fn killed_saves(rig: &Rig) {
    let eve = rig.create("Eve");
    let path = eve.path();
    drop(eve);
    let mut last = 0;
    let mut leftovers = 0;
    for round in 0..60u64 {
        let mut child = rig.child(&["child-save", path.to_str().unwrap()]);
        tokio::time::sleep(Duration::from_millis(330 + round * 37 % 260)).await;
        child.kill().unwrap();
        child.wait().unwrap();
        leftovers += path.with_extension("tmp").exists() as u32;
        let seen = reopen(&path).wallet.lock().unwrap().state.tip;
        assert!(seen >= last, "a crash brought back older data");
        last = seen;
    }

    assert!(last > 0 && leftovers > 0, "no kill landed inside a save");
    println!("saving: 60 kills while saving, {leftovers} of them mid-write, the file opened every time after {last} saves");
}

async fn crashed_payment(rig: &Rig, alice: &mut Holder, kind: u32) {
    let mut frank = rig.create(&format!("Frank {kind}"));
    let to = frank.address(0, 1);
    alice.sync(&rig.node).await.unwrap();
    let before = alice.balance(0);
    rig.fault(kind);
    let mut child = rig.child(&["child-send", alice.path().to_str().unwrap(), &to]);
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert!(child.try_wait().unwrap().is_none(), "the child should hang inside the send");
    child.kill().unwrap();
    child.wait().unwrap();
    rig.fault(PASS);

    *alice = reopen(&alice.path());
    assert_eq!(alice.pending(), 1, "the payment is on record after the crash");
    assert!(alice.balance(0).total < before.total);
    alice.sync(&rig.node).await.unwrap();
    assert_eq!(alice.pending(), 1);
    if kind == SWALLOW_REPLY {
        rig.mine(1).await;
        alice.sync(&rig.node).await.unwrap();
        frank.sync(&rig.node).await.unwrap();
        assert_eq!(frank.balance(0).total, UNIT);
        let sent = alice.wallet.lock().unwrap().state.history(0).into_iter().find(|e| e.to.iter().any(|(a, _)| *a == to)).expect("recipient kept");
        assert!(sent.height.is_some() && sent.amount == UNIT && !sent.tx_key.is_empty());
        println!("crash while sending, node had it: shown as pending, then confirmed once, recipient and key kept");
        return;
    }

    for info in alice.wallet.lock().unwrap().state.txs.values_mut().filter(|t| t.height.is_none()) {
        info.sent.as_mut().unwrap().created -= GRACE;
    }

    for _ in 0..3 {
        alice.sync(&rig.node).await.unwrap();
    }

    assert_eq!(alice.pending(), 0);
    assert_eq!(alice.balance(0), before, "the money is available again");
    println!("crash while sending, node never got it: marked failed after the waiting time, money released");
}

async fn failed_payments(rig: &Rig, alice: &mut Holder) {
    let mut gina = rig.create("Gina");
    let slow = Node::connect(&format!("http://{PROXY}"), None).await.expect("proxy");
    alice.sync(&rig.node).await.unwrap();
    let before = alice.balance(0);
    let plan = draft(&[(gina.address(0, 1), UNIT)], false);

    rig.fault(REFUSE);
    assert!(matches!(pay(&slow, alice, plan.clone()).await, Err(TransferError::Rejected(_))));
    assert_eq!((alice.balance(0), alice.pending()), (before, 0), "rejected payment leaves no trace");

    let block = alice.path().with_extension("tmp");
    let _ = std::fs::remove_file(&block);
    std::fs::create_dir(&block).unwrap();
    rig.fault(PASS);
    let Err(err) = pay(&slow, alice, plan.clone()).await else { panic!("sent without saving") };
    assert!(matches!(err, TransferError::Save(_)));
    println!("disk error while sending: \"{err}\"");
    std::fs::remove_dir(&block).unwrap();
    assert_eq!((alice.balance(0), alice.pending()), (before, 0));
    assert!(rig.node.pool().await.unwrap().is_empty(), "nothing reached the node");
    assert_eq!(reopen(&alice.path()).balance(0), before);

    rig.fault(CUT_REPLY);
    let lost = pay(&slow, alice, plan.clone()).await;
    assert!(matches!(lost, Err(TransferError::Unclear)), "lost reply");
    assert_eq!(alice.pending(), 1, "the unclear payment stays in History");
    rig.fault(PASS);
    let again = pay(&rig.node, alice, plan).await;
    println!("lost reply, node had it: first \"{}\", retry \"{}\"", lost.err().unwrap(), again.as_ref().err().map(|e| e.to_string()).unwrap_or("accepted".into()));
    assert!(again.is_err(), "the retry must not pay twice");
    rig.mine(1).await;
    alice.sync(&rig.node).await.unwrap();
    gina.sync(&rig.node).await.unwrap();
    assert_eq!(gina.balance(0).total, UNIT, "paid exactly once");
    assert_eq!(alice.pending(), 0);
    let to = gina.address(0, 1);
    let guard = alice.wallet.lock().unwrap();
    let kept = guard.state.txs.values().any(|t| t.height.is_some() && t.sent.as_ref().is_some_and(|s| s.to.iter().any(|(a, _)| *a == to)));
    assert!(kept, "recipient and key kept for the payment that went out");
}

async fn short_chain(rig: &Rig, alice: &mut Holder) {
    alice.sync(&rig.node).await.unwrap();
    rig.pop(4).await;
    alice.sync(&rig.node).await.expect("a node that is a few blocks behind is fine");
    rig.mine(6).await;
    alice.sync(&rig.node).await.expect("recovers once the node catches up");
    let mut fresh = reopen(&alice.path());
    fresh.wallet.lock().unwrap().state.reset_scan(1);
    fresh.sync(&rig.node).await.unwrap();
    assert_eq!(fresh.balance(0), alice.balance(0), "same balance as a full rescan");
    println!("node 4 blocks behind, then a reorganised chain: same balance as a full rescan");
}

async fn run(home: PathBuf, url: String) {
    let _ = std::fs::remove_dir_all(&home);
    let node = Node::connect(&url, None).await.expect("node");
    let info = node.info().await.expect("info");
    assert_eq!(info.network, "fakechain", "this only runs on a private regtest chain");
    let faults = Arc::new(Faults::default());
    tokio::spawn(serve(TcpListener::bind(PROXY).await.expect("proxy port"), url.clone(), faults.clone()));

    let mut rig = Rig { home, url, node, faults, miner: String::new() };
    let mut alice = rig.create("Alice");
    rig.miner = alice.address(0, 0);
    rig.mine(260).await;
    alice.sync(&rig.node).await.expect("first sync");
    rig.miner = rig.create("Miner").address(0, 0);

    send_all(&rig, &mut alice).await;
    many_coins(&rig, &mut alice).await;
    interrupted_sync(&rig, &mut alice).await;
    killed_saves(&rig).await;
    crashed_payment(&rig, &mut alice, SWALLOW_REPLY).await;
    crashed_payment(&rig, &mut alice, SWALLOW_REQUEST).await;
    failed_payments(&rig, &mut alice).await;
    short_chain(&rig, &mut alice).await;
    println!("ALL CHECKS PASSED");
}

fn sent_count(holder: &Holder) -> usize {
    holder.wallet.lock().unwrap().state.txs.values().filter(|t| t.sent.as_ref().is_some_and(|s| !s.to.is_empty() && !s.tx_key.is_empty())).count()
}

async fn rescanned(path: &Path, password: &str, node: &Node) -> Balance {
    let mut fresh = Holder::new(Wallet::open(path, password).expect("wallet"));
    fresh.wallet.lock().unwrap().state.reset_scan(1);
    fresh.sync(node).await.unwrap();

    fresh.balance(0)
}

async fn compat(home: PathBuf, url: String) {
    let node = Node::connect(&url, None).await.expect("node");
    let mut rig = Rig { home: home.clone(), url, node, faults: Arc::new(Faults::default()), miner: String::new() };
    let dir = hollow_core::wallet::wallet_dir(&home);
    let alice_path = dir.join(hollow_core::wallet::file_name("Alice"));
    let bob_path = dir.join(hollow_core::wallet::file_name("Bob"));
    let mut alice = Holder::new(Wallet::open(&alice_path, "pw-alice").expect("old Alice opens"));
    let mut bob = Holder::new(Wallet::open(&bob_path, "pw-bob").expect("old Bob opens"));
    let stored = (alice.balance(0), bob.balance(0));
    let details = (sent_count(&alice), sent_count(&bob));
    assert!(details.0 > 0 && details.1 > 0, "old payments carry recipients and keys");

    alice.sync(&rig.node).await.expect("old Alice syncs");
    bob.sync(&rig.node).await.expect("old Bob syncs");
    assert_eq!((alice.balance(0), bob.balance(0)), stored, "same balances as the old version saved");
    assert_eq!(rescanned(&alice_path, "pw-alice", &rig.node).await, stored.0, "Alice matches a full rescan");
    assert_eq!(rescanned(&bob_path, "pw-bob", &rig.node).await, stored.1, "Bob matches a full rescan");

    rig.miner = alice.address(0, 0);
    let to = bob.address(0, 2);
    pay_with(&rig.node, &alice, draft(&[(to, UNIT / 4)], false), "pw-alice").await.expect("old wallet can send");
    rig.mine(10).await;
    alice.sync(&rig.node).await.unwrap();
    bob.sync(&rig.node).await.unwrap();
    alice.syncer.save(&alice.wallet).unwrap();
    bob.syncer.save(&bob.wallet).unwrap();
    assert_eq!(bob.balance(0).total, stored.1.total + UNIT / 4, "payment arrived");
    assert_eq!(sent_count(&alice), details.0 + 1);

    let again = Holder::new(Wallet::open(&alice_path, "pw-alice").expect("reopens"));
    assert_eq!(again.balance(0), alice.balance(0));
    println!("old wallets: opened, same balances, {} + {} old payments kept their details, sent and received, reopened", details.0, details.1);
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = PathBuf::from(args.get(1).expect("mode and path"));
    match args[0].as_str() {
        "run" => run(path, args.get(2).cloned().unwrap_or_else(|| "http://127.0.0.1:28081".into())).await,
        "compat" => compat(path, args.get(2).cloned().unwrap_or_else(|| "http://127.0.0.1:28081".into())).await,
        "secrets" => {
            let wallet = Wallet::open(&path, PASSWORD).expect("wallet");
            let keys = &wallet.keys;
            println!("{PASSWORD}\n{}", wallet.seed(PASSWORD).expect("seed").as_str());
            println!("{}\n{}\n{}", keys.spend_hex().expect("spend").as_str(), keys.view_hex().as_str(), keys.address(0, 0));
        }
        "child-save" => {
            let holder = reopen(&path);
            loop {
                let mut guard = holder.wallet.lock().unwrap();
                guard.state.tip += 1;
                guard.save().unwrap();
            }
        }
        mode => {
            let node = Node::connect(&format!("http://{PROXY}"), None).await.expect("proxy");
            let mut holder = reopen(&path);
            if mode == "child-send" {
                pay(&node, &holder, draft(&[(args[2].clone(), UNIT)], false)).await.expect("send");
                return;
            }

            loop {
                holder.sync(&node).await.expect("sync");
                holder.syncer.save(&holder.wallet).unwrap();
            }
        }
    }
}
