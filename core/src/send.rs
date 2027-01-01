use std::collections::HashMap;

use monero_wallet::address::{MoneroAddress, SubaddressIndex};
use monero_wallet::interface::prelude::*;
use monero_wallet::ringct::RctType;
use monero_wallet::send::{Change, SendError, SignableTransaction};
use monero_wallet::{OutputWithDecoys, WalletOutput};
use rand_core::{OsRng, RngCore};
use zeroize::Zeroizing;

use crate::node::Node;
use crate::state::{Hash, Sent, TxInfo};
use crate::sync::Shared;

const RING: u8 = 16;
const MAX_INPUTS: usize = 60;
const MAX_FEE_PER_WEIGHT: u64 = 10_000_000;

#[derive(Debug, thiserror::Error)]
pub enum TransferError {
    #[error("Not enough unlocked funds. You can spend {available}, this needs {needed}.")]
    Funds { available: String, needed: String },
    #[error("Funds are split across too many small outputs to send in one transaction. Try a smaller amount.")]
    TooManyInputs,
    #[error("Enter an amount above zero.")]
    Zero,
    #[error("This wallet is view-only, so it can't sign transactions.")]
    ViewOnly,
    #[error("Wrong password.")]
    Password,
    #[error("The node rejected the transaction: {0}")]
    Rejected(String),
    #[error("{0}")]
    Node(String),
    #[error("The connection dropped before the node answered, so this payment may have gone out. Wait for the next block and check History before you try again.")]
    Unclear,
    #[error("{0} Nothing was sent.")]
    Save(String),
    #[error("Couldn't build the transaction: {0}")]
    Build(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Priority {
    Low,
    Normal,
    High,
    Urgent,
}

impl Priority {
    pub const ALL: [Priority; 4] = [Priority::Low, Priority::Normal, Priority::High, Priority::Urgent];

    pub fn label(self) -> &'static str {
        match self {
            Priority::Low => "Low",
            Priority::Normal => "Normal",
            Priority::High => "High",
            Priority::Urgent => "Urgent",
        }
    }

    fn fee(self) -> FeePriority {
        match self {
            Priority::Low => FeePriority::Unimportant,
            Priority::Normal => FeePriority::Normal,
            Priority::High => FeePriority::Elevated,
            Priority::Urgent => FeePriority::Priority,
        }
    }
}

#[derive(Clone)]
pub struct Draft {
    pub to: Vec<(MoneroAddress, u64)>,
    pub sweep: bool,
    pub priority: Priority,
    pub account: u32,
}

#[derive(Clone)]
pub struct Prepared {
    tx: SignableTransaction,
    pub fee: u64,
    pub amount: u64,
    pub change: u64,
    pub inputs: Vec<Hash>,
    pub to: Vec<(String, u64)>,
    pub account: u32,
    pub tx_key: String,
}

struct Candidate {
    key: Hash,
    amount: u64,
    output: WalletOutput,
}

fn candidates(wallet: &Shared, account: u32) -> Result<Vec<Candidate>, TransferError> {
    let guard = wallet.lock().expect("wallet lock");
    if !guard.keys.can_spend() {
        return Err(TransferError::ViewOnly);
    }

    let mut out = Vec::new();
    for owned in guard.state.spendable(account) {
        let bytes = hex::decode(&owned.blob).map_err(|e| TransferError::Build(e.to_string()))?;
        let output = WalletOutput::read(&mut bytes.as_slice()).map_err(|e| TransferError::Build(e.to_string()))?;
        out.push(Candidate { key: owned.key, amount: owned.amount, output });
    }

    out.sort_by(|a, b| b.amount.cmp(&a.amount));

    Ok(out)
}

pub async fn prepare(node: &Node, wallet: &Shared, draft: Draft) -> Result<Prepared, TransferError> {
    let wanted: u64 = draft.to.iter().map(|(_, a)| *a).sum();
    if !draft.sweep && (wanted == 0 || draft.to.iter().any(|(_, a)| *a == 0)) {
        return Err(TransferError::Zero);
    }

    let pool = candidates(wallet, draft.account)?;
    let available: u64 = pool.iter().map(|c| c.amount).sum();
    if available == 0 || (!draft.sweep && wanted > available) {
        return Err(funds(available, wanted));
    }

    let rate = node.daemon.fee_rate(draft.priority.fee(), MAX_FEE_PER_WEIGHT).await.map_err(|e| TransferError::Node(e.to_string()))?;
    let tip = node.daemon.latest_block_number().await.map_err(|e| TransferError::Node(e.to_string()))?;
    let change = change_for(wallet, draft.account);
    let mut builder = Builder { node, rate, tip, change, decoys: HashMap::new() };
    match draft.sweep {
        true => builder.sweep(pool, draft).await,
        false => builder.pay(pool, draft, wanted, available).await,
    }
}

fn funds(available: u64, needed: u64) -> TransferError {
    TransferError::Funds { available: crate::amount::format(available), needed: crate::amount::format(needed) }
}

fn change_for(wallet: &Shared, account: u32) -> Change {
    let guard = wallet.lock().expect("wallet lock");

    Change::new(guard.keys.view_pair(), SubaddressIndex::new(account, 0)).expect("change address")
}

struct Builder<'a> {
    node: &'a Node,
    rate: FeeRate,
    tip: usize,
    change: Change,
    decoys: HashMap<Hash, OutputWithDecoys>,
}

impl Builder<'_> {
    async fn ring(&mut self, picked: &[&Candidate]) -> Result<Vec<OutputWithDecoys>, TransferError> {
        let mut out = Vec::with_capacity(picked.len());
        for cand in picked {
            if !self.decoys.contains_key(&cand.key) {
                let ring = OutputWithDecoys::new(&mut OsRng, &self.node.daemon, RING, self.tip, cand.output.clone()).await.map_err(|e| TransferError::Node(format!("decoys: {e}")))?;
                self.decoys.insert(cand.key, ring);
            }

            out.push(self.decoys[&cand.key].clone());
        }

        Ok(out)
    }

    fn build(&self, inputs: Vec<OutputWithDecoys>, payments: Vec<(MoneroAddress, u64)>) -> Result<SignableTransaction, SendError> {
        let mut ovk = Zeroizing::new([0u8; 32]);
        OsRng.fill_bytes(ovk.as_mut());

        SignableTransaction::new(RctType::ClsagBulletproofPlus, ovk, inputs, payments, self.change.clone(), vec![], self.rate)
    }

    async fn pay(&mut self, pool: Vec<Candidate>, draft: Draft, wanted: u64, available: u64) -> Result<Prepared, TransferError> {
        let mut count = 0;
        let mut covered = 0u64;
        while covered < wanted && count < pool.len() {
            covered += pool[count].amount;
            count += 1;
        }

        loop {
            if count > MAX_INPUTS {
                return Err(TransferError::TooManyInputs);
            }

            let picked: Vec<&Candidate> = pool.iter().take(count).collect();
            let rings = self.ring(&picked).await?;
            let err = match self.build(rings, draft.to.clone()) {
                Ok(tx) => return Ok(finish(tx, &picked, &draft, wanted)),
                Err(err) => err,
            };
            let necessary_fee = match err {
                SendError::NotEnoughFunds { necessary_fee, .. } => necessary_fee,
                other => return Err(TransferError::Build(other.to_string())),
            };
            if count >= pool.len() {
                return Err(funds(available, wanted + necessary_fee.unwrap_or(0)));
            }

            count += 1;
        }
    }

    async fn sweep(&mut self, pool: Vec<Candidate>, draft: Draft) -> Result<Prepared, TransferError> {
        if pool.len() > MAX_INPUTS {
            return Err(TransferError::TooManyInputs);
        }

        let picked: Vec<&Candidate> = pool.iter().collect();
        let total: u64 = picked.iter().map(|c| c.amount).sum();
        let dest = draft.to[0].0;
        let rings = self.ring(&picked).await?;
        let probe = self.build(rings.clone(), vec![(dest, 1)]).map_err(|e| TransferError::Build(e.to_string()))?;
        let fee = probe.necessary_fee();
        if fee >= total {
            return Err(funds(total, fee));
        }

        let amount = total - fee;
        let tx = self.build(rings, vec![(dest, amount)]).map_err(|e| TransferError::Build(e.to_string()))?;
        let mut final_draft = draft.clone();
        final_draft.to = vec![(dest, amount)];

        Ok(finish(tx, &picked, &final_draft, amount))
    }
}

fn finish(tx: SignableTransaction, picked: &[&Candidate], draft: &Draft, amount: u64) -> Prepared {
    let fee = tx.necessary_fee();
    let inputs_total: u64 = picked.iter().map(|c| c.amount).sum();
    let tx_key = hex::encode(<[u8; 32]>::from(*tx.transaction_keys().0));

    Prepared {
        tx,
        fee,
        amount,
        change: inputs_total.saturating_sub(amount + fee),
        inputs: picked.iter().map(|c| c.key).collect(),
        to: draft.to.iter().map(|(a, v)| (a.to_string(), *v)).collect(),
        account: draft.account,
        tx_key,
    }
}

pub async fn submit(node: &Node, wallet: &Shared, prepared: Prepared, password: &str) -> Result<Hash, TransferError> {
    let (spend, own) = {
        let guard = wallet.lock().expect("wallet lock");
        if !guard.check_password(password) {
            return Err(TransferError::Password);
        }

        (guard.keys.spend_key().cloned().ok_or(TransferError::ViewOnly)?, guard.own_payments(&prepared.to))
    };

    let Prepared { tx, fee, amount, change, inputs, to, account, tx_key } = prepared;
    let signed = tx.sign(&mut OsRng, &spend).map_err(|e| TransferError::Build(e.to_string()))?;
    drop(spend);
    let hash = signed.hash();
    let now = crate::keys::now();
    let sent = Sent { to, amount, change, tx_key, account, created: now, own };
    record(wallet, hash, &inputs, TxInfo { height: None, timestamp: now, fee, sent: Some(sent), note: String::new(), failed: false })?;
    if let Err(err) = node.daemon.publish_transaction(&signed).await {
        let unclear = !matches!(err, PublishTransactionError::TransactionRejected(_));
        release(wallet, hash, unclear);
        return Err(match err {
            PublishTransactionError::TransactionRejected(reason) if reason.is_empty() => TransferError::Rejected("it gave no reason. The coins may already be spent.".into()),
            PublishTransactionError::TransactionRejected(reason) => TransferError::Rejected(reason),
            _ => TransferError::Unclear,
        });
    }

    Ok(hash)
}

fn record(wallet: &Shared, hash: Hash, inputs: &[Hash], info: TxInfo) -> Result<(), TransferError> {
    let mut guard = wallet.lock().expect("wallet lock");
    for out in guard.state.outputs.iter_mut().filter(|o| inputs.contains(&o.key)) {
        out.pending = Some(hash);
    }

    guard.state.txs.insert(hex::encode(hash), info);
    let saved = guard.save();
    drop(guard);

    saved.map_err(|e| {
        release(wallet, hash, false);
        TransferError::Save(format!("{e}."))
    })
}

fn release(wallet: &Shared, hash: Hash, keep_record: bool) {
    let mut guard = wallet.lock().expect("wallet lock");
    for out in guard.state.outputs.iter_mut().filter(|o| o.pending == Some(hash)) {
        out.pending = None;
    }

    if !keep_record {
        guard.state.txs.remove(&hex::encode(hash));
    }

    let _ = guard.save();
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use curve25519_dalek::constants::ED25519_BASEPOINT_TABLE;
    use monero_wallet::address::Network;
    use monero_wallet::block::{Block, BlockHeader};
    use monero_wallet::ed25519::{Commitment, CompressedPoint, Point, Scalar};
    use monero_wallet::interface::ScannableBlock;
    use monero_wallet::transaction::{Input, Timelock, Transaction, TransactionPrefix};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};

    use super::*;
    use crate::state::{Balance, Owned};
    use crate::sync::{Progress, Syncer};
    use crate::wallet::{BlockScan, Restore, Wallet};

    const COIN: u64 = 5_000_000_000_000;
    const PAID: u64 = 3_000_000_000_000;
    const TAKEN: &str = r#"{"status":"OK","double_spend":false,"fee_too_low":false,"invalid_input":false,"invalid_output":false,"low_mixin":false,"not_relayed":false,"overspend":false,"too_big":false,"too_few_outputs":false,"reason":""}"#;

    // The head and the body of what was asked.
    async fn request(stream: &mut TcpStream) -> Option<(String, Vec<u8>)> {
        let mut raw = Vec::new();
        loop {
            if let Some(at) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                let (head, body) = (String::from_utf8_lossy(&raw[..at]).to_string(), &raw[at + 4..]);
                let size = head.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse().ok())).unwrap_or(0);
                if body.len() >= size {
                    return Some((head, body.to_vec()));
                }
            }

            if stream.read_buf(&mut raw).await.ok()? == 0 {
                return None;
            }
        }
    }

    // Takes a payment and answers with the given reply, or hangs up without a word.
    async fn fake_node(reply: Option<&'static str>) -> Node {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let Some((head, _)) = request(&mut stream).await else { continue };
                let body = match head.starts_with("POST /send_raw_transaction") {
                    true => reply,
                    false => Some("[]"),
                };
                if let Some(body) = body {
                    let _ = stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await;
                }
            }
        });

        Node::connect(&url, None).await.unwrap()
    }

    fn point() -> Point {
        Point::from(&Scalar::random(&mut OsRng).into() * ED25519_BASEPOINT_TABLE)
    }

    // A made-up coin that this wallet can sign for, among 15 made-up decoys.
    fn give_coin(wallet: &mut Wallet) -> OutputWithDecoys {
        let spend: curve25519_dalek::Scalar = (**wallet.keys.spend_key().unwrap()).into();
        let offset = Scalar::random(&mut OsRng);
        let key = Point::from(&(spend + offset.into()) * ED25519_BASEPOINT_TABLE);
        let commitment = Commitment::new(Scalar::random(&mut OsRng), COIN);
        let mut raw = key.compress().to_bytes().to_vec();
        offset.write(&mut raw).unwrap();
        commitment.write(&mut raw).unwrap();
        raw.push(RING);
        raw.extend([1u8; RING as usize]);
        raw.push(0);
        for member in 0..RING {
            let pair = match member {
                0 => [key, commitment.commit()],
                _ => [point(), point()],
            };
            raw.extend(pair.iter().flat_map(|p| p.compress().to_bytes()));
        }

        wallet.state.tip = 500;
        wallet.state.outputs.push(Owned {
            blob: String::new(),
            tx: [7; 32],
            key: key.compress().to_bytes(),
            key_image: wallet.keys.key_image(key, offset),
            height: 100,
            amount: COIN,
            account: 0,
            index: 0,
            unlock_height: 110,
            spent: None,
            spent_height: None,
            pending: None,
            frozen: false,
        });

        OutputWithDecoys::read(&mut raw.as_slice()).unwrap()
    }

    fn stranger() -> MoneroAddress {
        crate::keys::Mnemonic::generate().keys(Network::Mainnet).address(0, 0)
    }

    fn payment(wallet: &Shared, ring: OutputWithDecoys, to: MoneroAddress) -> Prepared {
        let rate = FeeRate::new(20_000, 10_000).unwrap();
        let tx = SignableTransaction::new(RctType::ClsagBulletproofPlus, Zeroizing::new([3; 32]), vec![ring], vec![(to, PAID)], change_for(wallet, 0), vec![], rate).unwrap();
        let fee = tx.necessary_fee();
        let inputs = wallet.lock().unwrap().state.outputs.iter().map(|o| o.key).collect();

        Prepared { tx, fee, amount: PAID, change: COIN - PAID - fee, inputs, to: vec![(to.to_string(), PAID)], account: 0, tx_key: String::new() }
    }

    #[tokio::test]
    async fn a_dropped_connection_does_not_raise_the_balance() {
        let dir = std::env::temp_dir().join(format!("hollow-dropped-send-{}", std::process::id()));
        let (wallet, _) = Wallet::create(&dir, "Cut off", "long enough", Network::Mainnet, Restore::Fresh, None).unwrap();
        let shared: Shared = Arc::new(Mutex::new(wallet));
        let ring = give_coin(&mut shared.lock().unwrap());
        let first = payment(&shared, ring.clone(), stranger());
        let retry = payment(&shared, ring, stranger());
        let change = retry.change;
        let balance = || shared.lock().unwrap().state.balance(0);
        let untouched = Balance { total: COIN, unlocked: COIN };
        assert_eq!(balance(), untouched);

        let lost = submit(&fake_node(None).await, &shared, first, "long enough").await;
        assert!(matches!(lost, Err(TransferError::Unclear)), "{lost:?}");
        assert_eq!(balance(), untouched, "the coin is free for a retry, so the change isn't on its way");
        assert!(shared.lock().unwrap().state.history(0).iter().any(|e| e.pending()), "the payment stays in History");

        let hash = submit(&fake_node(Some(TAKEN)).await, &shared, retry, "long enough").await.unwrap();
        assert_eq!(balance(), Balance { total: change, unlocked: 0 }, "only the change of the retry is on its way");

        let image = shared.lock().unwrap().state.outputs[0].key_image.unwrap();
        let block = BlockScan { height: 501, hash: [1; 32], previous: [0; 32], timestamp: 0, found: vec![], inputs: vec![(image, hash)], fees: HashMap::new() };
        shared.lock().unwrap().apply(block);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(balance(), Balance::default(), "the lost payment can't bring any change once its coin is spent");
    }

    #[tokio::test]
    async fn a_payment_to_oneself_stays_in_the_total() {
        let dir = std::env::temp_dir().join(format!("hollow-own-address-{}", std::process::id()));
        // The account and address that get paid. The last one was never handed out here, but the scan would find it.
        for (account, index) in [(0, 0), (0, 1), (1, 0), (0, 40)] {
            let (mut wallet, _) = Wallet::create(&dir, &format!("Own {account} {index}"), "long enough", Network::Mainnet, Restore::Fresh, None).unwrap();
            wallet.new_address(0, "Savings");
            wallet.new_account("Rent");
            let to = wallet.keys.address(account, index);
            let ring = give_coin(&mut wallet);
            let shared: Shared = Arc::new(Mutex::new(wallet));
            let sent = payment(&shared, ring, to);
            let (fee, change) = (sent.fee, sent.change);
            let hash = submit(&fake_node(Some(TAKEN)).await, &shared, sent, "long enough").await.unwrap();

            let mut guard = shared.lock().unwrap();
            let waiting = [0, 1].map(|a| guard.state.balance(a));
            assert_eq!(waiting[0].total + waiting[1].total, COIN - fee, "paid {account}/{index}, so only the fee is gone");
            assert_eq!(waiting[account as usize].total, if account == 0 { COIN - fee } else { PAID });
            assert!(waiting.iter().all(|b| b.unlocked == 0));

            // The block brings both coins, the way Wallet::add_output adds them.
            let coin = Owned { pending: None, ..guard.state.outputs[0].clone() };
            let block = BlockScan { height: 501, hash: [1; 32], previous: [0; 32], timestamp: 0, found: vec![], inputs: vec![(coin.key_image.unwrap(), hash)], fees: HashMap::new() };
            guard.apply(block);
            guard.state.outputs.push(Owned { tx: hash, key: [2; 32], key_image: None, height: 501, unlock_height: 511, amount: PAID, account, index, ..coin.clone() });
            guard.state.outputs.push(Owned { tx: hash, key: [3; 32], key_image: None, height: 501, unlock_height: 511, amount: change, ..coin });
            assert_eq!([0, 1].map(|a| guard.state.balance(a)), waiting, "paid {account}/{index}, and the block changes nothing");
        }

        std::fs::remove_dir_all(&dir).unwrap();
    }

    // A block with these payments in it, the way a node hands it over.
    fn block(height: usize, txs: Vec<Transaction>) -> ScannableBlock {
        let prefix = TransactionPrefix { additional_timelock: Timelock::Block(height + 60), inputs: vec![Input::Gen(height)], outputs: vec![], extra: vec![] };
        let header = BlockHeader { hardfork_version: 16, hardfork_signal: 16, timestamp: 0, previous: [0; 32], nonce: 0 };
        let hashes = txs.iter().map(|tx| tx.hash()).collect();
        let block = Block::new(header, Transaction::V2 { prefix, proofs: None }, hashes).unwrap();

        ScannableBlock { block, transactions: txs.into_iter().map(|tx| tx.into()).collect(), output_index_for_first_ringct_output: Some(0) }
    }

    #[tokio::test]
    async fn payments_that_share_a_key_count_once() {
        let dir = std::env::temp_dir().join(format!("hollow-shared-key-{}", std::process::id()));
        let open = |name: &str| Wallet::create(&dir, name, "long enough", Network::Mainnet, Restore::Fresh, None).unwrap().0;
        let mut payer = open("Payer");
        let ring = give_coin(&mut payer);
        let spend = payer.keys.spend_key().unwrap().clone();
        let payer: Shared = Arc::new(Mutex::new(payer));
        // The amount isn't part of what the one-time key is made from, so these two payments get the same one.
        let pay = |to: MoneroAddress, amount: u64| {
            let rate = FeeRate::new(20_000, 10_000).unwrap();
            let tx = SignableTransaction::new(RctType::ClsagBulletproofPlus, Zeroizing::new([3; 32]), vec![ring.clone()], vec![(to, amount)], change_for(&payer, 0), vec![], rate).unwrap();

            tx.sign(&mut OsRng, &spend).unwrap()
        };

        let mut seen = Vec::new();
        for (name, index, amounts) in [("Small first", 0, [PAID / 3, PAID]), ("Large first", 1, [PAID, PAID / 3])] {
            let mut wallet = open(name);
            wallet.new_address(0, "Shop");
            let to = wallet.keys.address(0, index);
            let blocks = vec![block(501, amounts.map(|amount| pay(to, amount)).into())];
            let scan = crate::sync::scan_blocks(&wallet.scanner().0, blocks).unwrap().remove(0);
            let keys: Vec<Hash> = scan.found.iter().map(|f| f.output.key().compress().to_bytes()).collect();
            assert!(keys.len() == 2 && keys[0] == keys[1], "the block holds two payments with one key");

            wallet.apply(scan);
            wallet.state.tip = 511;
            let image = wallet.state.outputs[0].key_image.unwrap();
            let before = wallet.state.balance(0);
            let shared: Shared = Arc::new(Mutex::new(wallet));
            let coins = candidates(&shared, 0).unwrap().len();

            let spent = BlockScan { height: 512, hash: [1; 32], previous: [0; 32], timestamp: 0, found: vec![], inputs: vec![(image, [9; 32])], fees: HashMap::new() };
            let mut guard = shared.lock().unwrap();
            guard.apply(spent);
            seen.push((name, before, coins, guard.state.balance(0)));
        }

        std::fs::remove_dir_all(&dir).unwrap();
        let once = Balance { total: PAID, unlocked: PAID };
        assert_eq!(seen, [("Small first", once, 1, Balance::default()), ("Large first", once, 1, Balance::default())]);
    }

    #[tokio::test]
    async fn payments_to_every_address_made_since_the_last_sync_are_seen() {
        let dir = std::env::temp_dir().join(format!("hollow-many-addresses-{}", std::process::id()));
        let open = |name: &str| Wallet::create(&dir, name, "long enough", Network::Mainnet, Restore::Fresh, None).unwrap().0;
        let mut payer = open("Payer");
        let ring = give_coin(&mut payer);
        let spend = payer.keys.spend_key().unwrap().clone();
        let payer: Shared = Arc::new(Mutex::new(payer));

        let shop: Shared = Arc::new(Mutex::new(open("Shop")));
        let mut syncer = Syncer::new();
        syncer.scanner(&shop);
        let mut missed = Vec::new();
        let mut height = 500;
        // The wallet stays open the whole time, so the syncer still has the scanner from before these were made.
        for (addresses, accounts) in [(200, 0), (1, 0), (199, 0), (1, 0), (0, 49), (0, 1), (0, 50), (0, 1)] {
            let paid = {
                let mut guard = shop.lock().unwrap();
                let mut last = (0, 0);
                for _ in 0..addresses {
                    last = (0, guard.new_address(0, ""));
                }

                for _ in 0..accounts {
                    last = (guard.new_account("Till"), 0);
                }

                last
            };

            let to = shop.lock().unwrap().keys.address(paid.0, paid.1);
            let sent = payment(&payer, ring.clone(), to).tx.sign(&mut OsRng, &spend).unwrap();
            height += 1;
            let scan = crate::sync::scan_blocks(&syncer.scanner(&shop), vec![block(height, vec![sent])]).unwrap().remove(0);
            let mut guard = shop.lock().unwrap();
            guard.apply(scan);
            if guard.state.received_by(paid.0, paid.1) != PAID {
                missed.push(paid);
            }
        }

        std::fs::remove_dir_all(&dir).unwrap();
        assert!(missed.is_empty(), "payments to these (account, address) pairs never showed: {missed:?}");
    }

    #[tokio::test]
    async fn a_restored_wallet_sees_payments_far_apart_in_one_batch() {
        let dir = std::env::temp_dir().join(format!("hollow-far-apart-{}", std::process::id()));
        let open = |name: &str| Wallet::create(&dir, name, "long enough", Network::Mainnet, Restore::Fresh, None).unwrap().0;
        let mut payer = open("Payer");
        let ring = give_coin(&mut payer);
        let spend = payer.keys.spend_key().unwrap().clone();
        let payer: Shared = Arc::new(Mutex::new(payer));

        // The (account, address) pairs each block pays. A restored wallet only watches 200 addresses and 50 accounts past the ones it knows.
        let batches = [
            ("Next block", vec![vec![(0, 150)], vec![(0, 300)]]),
            ("Same block", vec![vec![(0, 150), (0, 300)]]),
            ("Steps", vec![vec![(0, 150)], vec![(0, 300)], vec![], vec![(0, 450)]]),
            ("Accounts", vec![vec![(40, 0)], vec![(80, 0)], vec![(80, 150)]]),
        ];
        let mut missed = Vec::new();
        for (name, batch) in batches {
            let shop: Shared = Arc::new(Mutex::new(open(name)));
            let paid: Vec<(u32, u32)> = batch.iter().flatten().copied().collect();
            let blocks = batch.into_iter().enumerate().map(|(at, paid)| {
                let txs = paid.into_iter().map(|(account, index)| {
                    let to = shop.lock().unwrap().keys.address(account, index);

                    payment(&payer, ring.clone(), to).tx.sign(&mut OsRng, &spend).unwrap()
                });

                block(501 + at, txs.collect())
            });
            let blocks = blocks.collect();
            let scans = Syncer::new().scan(&shop, blocks).await.unwrap();
            let mut guard = shop.lock().unwrap();
            for scan in scans {
                guard.apply(scan);
            }

            missed.extend(paid.into_iter().filter(|(account, index)| guard.state.received_by(*account, *index) != PAID).map(|at| (name, at)));
        }

        std::fs::remove_dir_all(&dir).unwrap();
        assert!(missed.is_empty(), "these payments never showed: {missed:?}");
    }

    fn size(len: usize) -> [u8; 4] {
        ((len as u32) << 2 | 2).to_le_bytes()
    }

    fn field(name: &str, kind: u8, len: usize) -> Vec<u8> {
        [&[name.len() as u8], name.as_bytes(), &[kind], &size(len)[..]].concat()
    }

    fn blob(name: &str, bytes: &[u8]) -> Vec<u8> {
        [&field(name, 0x0a, bytes.len()), bytes].concat()
    }

    // The answer to get_blocks.bin, in Monero's own binary format.
    fn blocks_bin(chain: &[(Block, Vec<Transaction>)]) -> Vec<u8> {
        let mut out = [&[1, 17, 1, 1, 1, 1, 2, 1, 1], &size(3)[..], &blob("status", b"OK")].concat();
        out.extend(field("blocks", 0x8c, chain.len()));
        for (block, txs) in chain {
            out.extend(size(if txs.is_empty() { 1 } else { 2 }));
            out.extend(blob("block", &block.serialize()));
            if !txs.is_empty() {
                out.extend(field("txs", 0x8c, txs.len()));
            }

            for tx in txs {
                let (pruned, _) = tx.clone().pruned_with_prunable();
                out.extend(size(2));
                out.extend(blob("blob", &pruned.serialize()));
                out.extend(blob("prunable_hash", &tx.prunable_hash().unwrap()));
            }
        }

        out.extend(field("output_indices", 0x8c, chain.len()));
        for (_, txs) in chain {
            out.extend([&size(1)[..], &field("indices", 0x8c, txs.len() + 1), &size(0)].concat());
            for tx in txs {
                let count = tx.prefix().outputs.len();
                out.extend([&size(1)[..], &field("indices", 0x85, count), &vec![0; count * 8]].concat());
            }
        }

        out
    }

    // Serves this chain, which starts at block 1.
    async fn chain_node(chain: Vec<(Block, Vec<Transaction>)>) -> Node {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let Some((head, body)) = request(&mut stream).await else { continue };
                let number = |name: &str| {
                    let at = body.windows(name.len()).position(|w| w == name.as_bytes()).unwrap() + name.len() + 1;

                    u64::from_le_bytes(body[at..at + 8].try_into().unwrap()) as usize
                };
                let reply = match head.split(' ').nth(1).unwrap_or_default() {
                    "/get_height" => format!(r#"{{"height":{},"status":"OK"}}"#, chain.len() + 1).into_bytes(),
                    "/get_blocks.bin" => {
                        let from = number("start_height") - 1;

                        blocks_bin(&chain[from..chain.len().min(from + number("max_block_count"))])
                    }
                    _ => b"[]".to_vec(),
                };
                let _ = stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", reply.len()).as_bytes()).await;
                let _ = stream.write_all(&reply).await;
            }
        });

        Node::connect(&url, None).await.unwrap()
    }

    #[tokio::test]
    async fn a_restored_wallet_sees_a_far_address_that_was_paid_first() {
        let dir = std::env::temp_dir().join(format!("hollow-far-first-{}", std::process::id()));
        let open = |name: &str| Wallet::create(&dir, name, "long enough", Network::Mainnet, Restore::Fresh, None).unwrap();
        let mut payer = open("Payer").0;
        let ring = give_coin(&mut payer);
        let spend = payer.keys.spend_key().unwrap().clone();
        let payer: Shared = Arc::new(Mutex::new(payer));
        let (mut shop, words) = open("Shop");
        shop.state.mark_used(0, 320);
        let pay = |index: u32| payment(&payer, ring.clone(), shop.keys.address(0, index)).tx.sign(&mut OsRng, &spend).unwrap();

        // Address 320 is past the 200 that a restored wallet watches, until address 150 turns up. The coin from address 300 is spent in the last blocks.
        let (first, second, near) = (pay(320), pay(300), pay(150));
        let scan = crate::sync::scan_blocks(&shop.scanner().0, vec![block(20, vec![second.clone()])]).unwrap().remove(0);
        let coin = &scan.found[0].output;
        let image = shop.keys.key_image(coin.key(), coin.key_offset()).unwrap();
        let mut spent = payment(&payer, ring.clone(), stranger()).tx.sign(&mut OsRng, &spend).unwrap();
        let Transaction::V2 { prefix, .. } = &mut spent else { panic!("a new payment is version 2") };
        let Input::ToKey { key_image, .. } = &mut prefix.inputs[0] else { panic!("a payment spends a coin") };
        *key_image = CompressedPoint::from(image);

        let mut chain: Vec<(Block, Vec<Transaction>)> = Vec::new();
        for height in 1..=260 {
            let txs = match height {
                10 => vec![first.clone()],
                20 => vec![second.clone()],
                230 => vec![near.clone()],
                255 => vec![spent.clone()],
                _ => vec![],
            };
            let mut made = block(height, txs.clone()).block;
            made.header.previous = chain.last().map(|(b, _)| b.hash()).unwrap_or_default();
            chain.push((made, txs));
        }

        let node = chain_node(chain).await;
        let restored = Wallet::create(&dir, "Restored", "long enough", Network::Mainnet, Restore::Seed(words.unwrap().to_string()), Some(1)).unwrap().0;
        let shared: Shared = Arc::new(Mutex::new(restored));
        let shown = Mutex::new(Vec::new());
        Syncer::new().run(&node, &shared, &|p: Progress| shown.lock().unwrap().push(p.scanned > p.tip)).await.unwrap();
        let guard = shared.lock().unwrap();
        std::fs::remove_dir_all(&dir).unwrap();

        assert_eq!([320, 300, 150].map(|index| guard.state.received_by(0, index)), [PAID; 3]);
        assert_eq!(guard.state.balance(0), Balance { total: 2 * PAID, unlocked: 2 * PAID }, "the coin from address 300 is spent");
        let shown = shown.into_inner().unwrap();
        assert_eq!(shown.iter().position(|synced| *synced), Some(shown.len() - 1), "it only says synced at the end");
    }
}
