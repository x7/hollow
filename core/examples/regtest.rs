use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use hollow_core::amount::{self, UNIT};
use hollow_core::node::Node;
use hollow_core::send::{self, Draft, Priority};
use hollow_core::state::Balance;
use hollow_core::sync::{Shared, Syncer};
use hollow_core::wallet::{Restore, Wallet};
use hollow_core::{keys, Network};

async fn rpc(url: &str, method: &str, params: serde_json::Value) -> serde_json::Value {
    let body = serde_json::json!({ "jsonrpc": "2.0", "id": 0, "method": method, "params": params });
    let resp = reqwest::Client::new().post(format!("{url}/json_rpc")).json(&body).send().await.expect("rpc");

    resp.json().await.expect("json")
}

async fn mine(url: &str, address: &str, blocks: u64) {
    let res = rpc(url, "generateblocks", serde_json::json!({ "amount_of_blocks": blocks, "wallet_address": address })).await;
    assert!(res.get("error").is_none(), "generateblocks failed: {res}");
}

async fn sync(node: &Node, wallet: &Shared, syncer: &mut Syncer) {
    let quiet = |_| {};
    syncer.run(node, wallet, &quiet).await.expect("sync");
}

fn balance(wallet: &Shared) -> Balance {
    wallet.lock().unwrap().state.balance(0)
}

fn show(name: &str, wallet: &Shared) {
    let bal = balance(wallet);
    println!("{name}: total {} / unlocked {}", amount::format(bal.total), amount::format(bal.unlocked));
}

fn address(wallet: &Shared, index: u32) -> String {
    wallet.lock().unwrap().keys.address(0, index).to_string()
}

#[tokio::main]
async fn main() {
    let mut args = std::env::args().skip(1);
    let home = PathBuf::from(args.next().expect("scratch dir"));
    let url = args.next().unwrap_or_else(|| "http://127.0.0.1:28081".into());
    let _ = std::fs::remove_dir_all(&home);

    let node = Node::connect(&url, None).await.expect("connect");
    let info = node.check_network("mainnet").await.expect("network");
    println!("node height {}", info.height);
    let start = info.height.saturating_sub(1).max(1);

    let (alice, words) = Wallet::create(&home, "Alice", "pw-alice", Network::Mainnet, Restore::Fresh, Some(start)).expect("alice");
    let words = words.expect("fresh seed").to_string();
    let (bob, _) = Wallet::create(&home, "Bob", "pw-bob", Network::Mainnet, Restore::Fresh, Some(start)).expect("bob");
    let alice: Shared = Arc::new(Mutex::new(alice));
    let bob: Shared = Arc::new(Mutex::new(bob));
    let (mut sa, mut sb) = (Syncer::new(), Syncer::new());

    let alice_main = address(&alice, 0);
    mine(&url, &alice_main, 320).await;
    let clock = std::time::Instant::now();
    sync(&node, &alice, &mut sa).await;
    println!("alice synced 320 blocks in {:?}", clock.elapsed());
    show("alice", &alice);
    let mined = balance(&alice);
    assert!(mined.total > 0 && mined.unlocked > 0 && mined.unlocked < mined.total, "coinbase lock not tracked");

    let bob_sub = {
        let mut guard = bob.lock().unwrap();
        let idx = guard.unused_address(0);
        guard.keys.address(0, idx).to_string()
    };
    println!("bob receives on subaddress {}", &bob_sub[..12]);
    let draft = Draft { to: vec![(keys::parse_address(Network::Mainnet, &bob_sub).unwrap(), 3 * UNIT / 2)], sweep: false, priority: Priority::Normal, account: 0 };
    let prepared = send::prepare(&node, &alice, draft.clone()).await.expect("prepare");
    println!("prepared: amount {} fee {} change {} inputs {}", amount::format(prepared.amount), amount::format(prepared.fee), amount::format(prepared.change), prepared.inputs.len());
    assert!(send::submit(&node, &alice, prepared.clone(), "wrong").await.is_err(), "wrong password accepted");
    let before = balance(&alice);
    let hash = send::submit(&node, &alice, prepared.clone(), "pw-alice").await.expect("submit");
    println!("sent {}", hex::encode(hash));
    let pending = balance(&alice);
    println!("alice right after send: total {} unlocked {}", amount::format(pending.total), amount::format(pending.unlocked));
    assert_eq!(pending.total, before.total - prepared.amount - prepared.fee, "pending balance off");

    mine(&url, &alice_main, 1).await;
    sync(&node, &alice, &mut sa).await;
    sync(&node, &bob, &mut sb).await;
    show("bob after 1 conf", &bob);
    let b1 = balance(&bob);
    assert_eq!(b1.total, 3 * UNIT / 2);
    assert_eq!(b1.unlocked, 0, "should still be locked");
    let hist = alice.lock().unwrap().state.history(0);
    let out = hist.iter().find(|e| e.hash == hash).expect("alice history has send");
    assert!(out.outgoing && out.amount == 3 * UNIT / 2 && out.fee == prepared.fee && out.height.is_some());
    println!("alice history: sent {} fee {} at {:?}", amount::format(out.amount), amount::format(out.fee), out.height);

    mine(&url, &alice_main, 10).await;
    sync(&node, &bob, &mut sb).await;
    sync(&node, &alice, &mut sa).await;
    show("bob after 11 conf", &bob);
    assert_eq!(balance(&bob).unlocked, 3 * UNIT / 2);
    let bob_hist = bob.lock().unwrap().state.history(0);
    assert_eq!(bob_hist.len(), 1);
    assert!(!bob_hist[0].outgoing && bob_hist[0].indexes == vec![1]);

    let sweep = Draft { to: vec![(keys::parse_address(Network::Mainnet, &alice_main).unwrap(), 0)], sweep: true, priority: Priority::Low, account: 0 };
    let prepared = send::prepare(&node, &bob, sweep).await.expect("prepare sweep");
    println!("sweep: amount {} fee {} change {}", amount::format(prepared.amount), amount::format(prepared.fee), amount::format(prepared.change));
    assert_eq!(prepared.amount + prepared.fee, 3 * UNIT / 2);
    send::submit(&node, &bob, prepared, "pw-bob").await.expect("sweep submit");
    mine(&url, &alice_main, 1).await;
    sync(&node, &bob, &mut sb).await;
    show("bob after sweep", &bob);
    assert_eq!(balance(&bob).total, 0);

    let tip_before = node.tip().await.unwrap();
    let raw = reqwest::Client::new().post(format!("{url}/pop_blocks")).json(&serde_json::json!({ "nblocks": 3 })).send().await.unwrap().text().await.unwrap();
    println!("pop_blocks: {}", raw.trim().replace('\n', " "));
    let bob_other = address(&bob, 0);
    mine(&url, &bob_other, 5).await;
    sync(&node, &alice, &mut sa).await;
    sync(&node, &bob, &mut sb).await;
    let tip_after = node.tip().await.unwrap();
    println!("reorg: tip {tip_before} -> {tip_after}");
    show("alice after reorg", &alice);
    show("bob after reorg", &bob);
    let sweep_entry = bob.lock().unwrap().state.history(0).into_iter().find(|e| e.outgoing).expect("bob send");
    println!("bob sweep after reorg: height {:?} pending {}", sweep_entry.height, sweep_entry.pending());

    let path = alice.lock().unwrap().path().to_path_buf();
    let reopened = Wallet::open(&path, "pw-alice").expect("reopen");
    assert_eq!(reopened.state.balance(0), balance(&alice));
    assert_eq!(reopened.seed("pw-alice").unwrap().as_str(), words);
    assert!(Wallet::open(&path, "nope").is_err());
    println!("reopen ok, seed ok");
    let spend = alice.lock().unwrap().keys.spend_hex().unwrap().to_string();
    println!("ALICE_SPEND={spend}");
    println!("ALICE_RESTORE={start}");
    println!("ALL CHECKS PASSED");
}
