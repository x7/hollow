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
    let spend = {
        let guard = wallet.lock().expect("wallet lock");
        if !guard.check_password(password) {
            return Err(TransferError::Password);
        }

        guard.keys.spend_key().cloned().ok_or(TransferError::ViewOnly)?
    };

    let Prepared { tx, fee, amount, change, inputs, to, account, tx_key } = prepared;
    let signed = tx.sign(&mut OsRng, &spend).map_err(|e| TransferError::Build(e.to_string()))?;
    drop(spend);
    let hash = signed.hash();
    let now = crate::keys::now();
    let sent = Sent { to, amount, change, tx_key, account, created: now };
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
