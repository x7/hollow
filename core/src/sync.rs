use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use monero_wallet::interface::prelude::*;
use monero_wallet::interface::ScannableBlock;
use monero_wallet::transaction::{Input, Transaction};
use monero_wallet::Scanner;
use rayon::prelude::*;

use crate::node::{Node, NodeError};
use crate::state::Hash;
use crate::wallet::{BlockScan, Found, Wallet};

const BATCH: u64 = 100;
const IN_FLIGHT: usize = 6;
const FRESH_MARGIN: u64 = 10;
const SAVE_EVERY: Duration = Duration::from_secs(20);
const PENDING_GRACE: u64 = 20 * 60;

#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error(transparent)]
    Node(#[from] NodeError),
    #[error("Couldn't read a block: {0}")]
    Scan(String),
    #[error("{0}")]
    Save(String),
}

impl From<InterfaceError> for SyncError {
    fn from(err: InterfaceError) -> SyncError {
        SyncError::Node(err.into())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Progress {
    pub start: u64,
    pub scanned: u64,
    pub tip: u64,
    pub blocks_per_sec: f64,
}

pub type Shared = Arc<Mutex<Wallet>>;

pub struct Syncer {
    scanner: Option<Scanner>,
    last_save: Instant,
    missing: HashMap<Hash, u32>,
}

impl Default for Syncer {
    fn default() -> Self {
        Syncer::new()
    }
}

impl Syncer {
    pub fn new() -> Syncer {
        Syncer { scanner: None, last_save: Instant::now(), missing: HashMap::new() }
    }

    pub fn reset(&mut self) {
        self.scanner = None;
    }

    fn scanner(&mut self, wallet: &Shared) -> Scanner {
        if let Some(scanner) = &self.scanner {
            return scanner.clone();
        }

        let fresh = wallet.lock().expect("wallet lock").scanner().0;
        self.scanner = Some(fresh.clone());

        fresh
    }

    pub async fn run(&mut self, node: &Node, wallet: &Shared, progress: &(dyn Fn(Progress) + Send + Sync)) -> Result<bool, SyncError> {
        let tip = node.daemon.latest_block_number().await? as u64;
        self.check_reorg(node, wallet, tip).await?;

        let start = start_height(wallet, tip);
        let mut changed = false;
        if start <= tip {
            changed = self.catch_up(node, wallet, start, tip, progress).await?;
        }

        {
            let mut guard = wallet.lock().expect("wallet lock");
            changed |= guard.state.tip != tip;
            guard.state.tip = tip;
        }

        progress(Progress { start, scanned: tip + 1, tip, blocks_per_sec: 0.0 });
        changed |= self.check_pending(node, wallet).await?;
        if changed {
            self.save(wallet)?;
        }

        Ok(changed)
    }

    async fn catch_up(&mut self, node: &Node, wallet: &Shared, start: u64, tip: u64, progress: &(dyn Fn(Progress) + Send + Sync)) -> Result<bool, SyncError> {
        let began = Instant::now();
        let mut next = start;
        let mut queue = VecDeque::new();
        let mut changed = false;
        loop {
            while queue.len() < IN_FLIGHT && next <= tip {
                let end = (next + BATCH - 1).min(tip);
                queue.push_back(spawn_fetch(node.clone(), next, end));
                next = end + 1;
            }

            let job = match queue.pop_front() {
                Some(job) => job,
                None => break,
            };
            let blocks = job.await.map_err(|e| SyncError::Scan(e.to_string()))??;
            let scanner = self.scanner(wallet);
            let scans = tokio::task::spawn_blocking(move || scan_blocks(&scanner, blocks)).await.map_err(|e| SyncError::Scan(e.to_string()))??;
            changed |= self.apply(wallet, scans, tip)?;

            let scanned = wallet.lock().expect("wallet lock").state.scanned;
            let rate = (scanned - start) as f64 / began.elapsed().as_secs_f64().max(0.001);
            progress(Progress { start, scanned, tip, blocks_per_sec: rate });
            if self.last_save.elapsed() > SAVE_EVERY {
                self.save(wallet)?;
            }
        }

        Ok(changed)
    }

    fn apply(&mut self, wallet: &Shared, scans: Vec<BlockScan>, tip: u64) -> Result<bool, SyncError> {
        let mut guard = wallet.lock().expect("wallet lock");
        let mut changed = false;
        for scan in scans {
            let expected = guard.state.block_hash(scan.height.wrapping_sub(1));
            if expected.is_some_and(|h| h != scan.previous) {
                return Err(SyncError::Scan("the chain changed while syncing".into()));
            }

            changed |= !scan.found.is_empty() || !scan.inputs.is_empty();
            if guard.apply(scan) {
                self.scanner = None;
            }
        }

        guard.state.tip = tip;

        Ok(changed)
    }

    async fn check_reorg(&mut self, node: &Node, wallet: &Shared, tip: u64) -> Result<(), SyncError> {
        let recent: Vec<(u64, String)> = wallet.lock().expect("wallet lock").state.recent.iter().rev().filter(|(height, _)| *height <= tip).cloned().collect();
        let mut fork = None;
        for (height, hash) in recent {
            let theirs = node.daemon.block_hash(height as usize).await?;
            if hex::encode(theirs) == hash {
                break;
            }

            fork = Some(height);
        }

        if let Some(height) = fork {
            wallet.lock().expect("wallet lock").state.rollback(height);
            self.scanner = None;
        }

        Ok(())
    }

    async fn check_pending(&mut self, node: &Node, wallet: &Shared) -> Result<bool, SyncError> {
        let waiting: Vec<(Hash, u64)> = {
            let guard = wallet.lock().expect("wallet lock");
            guard.state.txs.iter().filter(|(_, t)| t.height.is_none() && !t.failed).filter_map(|(k, t)| decode(k).map(|h| (h, t.sent.as_ref().map(|s| s.created).unwrap_or(0)))).collect()
        };
        if waiting.is_empty() {
            return Ok(false);
        }

        let pool = node.pool().await?;
        let now = crate::keys::now();
        let mut dropped = Vec::new();
        for (hash, created) in waiting {
            if pool.contains(&hash) {
                self.missing.remove(&hash);
                continue;
            }

            let misses = self.missing.entry(hash).or_default();
            *misses += 1;
            if *misses >= 3 && now.saturating_sub(created) > PENDING_GRACE {
                dropped.push(hash);
            }
        }

        if dropped.is_empty() {
            return Ok(false);
        }

        let mut guard = wallet.lock().expect("wallet lock");
        for hash in dropped {
            mark_failed(&mut guard, hash);
        }

        Ok(true)
    }

    pub fn save(&mut self, wallet: &Shared) -> Result<(), SyncError> {
        self.last_save = Instant::now();

        wallet.lock().expect("wallet lock").save().map_err(|e| SyncError::Save(e.to_string()))
    }
}

fn mark_failed(wallet: &mut Wallet, hash: Hash) {
    if let Some(info) = wallet.state.txs.get_mut(&hex::encode(hash)) {
        info.failed = true;
    }

    for out in wallet.state.outputs.iter_mut().filter(|o| o.pending == Some(hash)) {
        out.pending = None;
    }
}

fn decode(text: &str) -> Option<Hash> {
    let mut out = [0u8; 32];
    hex::decode_to_slice(text, &mut out).ok()?;

    Some(out)
}

fn spawn_fetch(node: Node, start: u64, end: u64) -> tokio::task::JoinHandle<Result<Vec<ScannableBlock>, SyncError>> {
    tokio::spawn(async move {
        let mut tries = 0;
        loop {
            let res = ProvidesScannableBlocks::contiguous_scannable_blocks(&node.daemon, start as usize..=end as usize).await;
            if res.is_ok() || tries >= 2 {
                return res.map_err(SyncError::from);
            }

            tries += 1;
            tokio::time::sleep(Duration::from_millis(600 * tries)).await;
        }
    })
}

pub fn scan_blocks(scanner: &Scanner, blocks: Vec<ScannableBlock>) -> Result<Vec<BlockScan>, SyncError> {
    blocks
        .into_par_iter()
        .map_init(|| scanner.clone(), |scanner, block| scan_one(scanner, block))
        .collect()
}

fn scan_one(scanner: &mut Scanner, block: ScannableBlock) -> Result<BlockScan, SyncError> {
    let header = &block.block.header;
    let height = block.block.number() as u64;
    let hash = block.block.hash();
    let previous = header.previous;
    let timestamp = header.timestamp;
    let miner = block.block.miner_transaction().hash();
    let mut inputs = Vec::new();
    let mut fees = HashMap::new();
    for (tx_hash, tx) in block.block.transactions.iter().zip(&block.transactions) {
        for input in &tx.prefix().inputs {
            if let Input::ToKey { key_image, .. } = input {
                inputs.push((key_image.to_bytes(), *tx_hash));
            }
        }

        if let Transaction::V2 { proofs: Some(proofs), .. } = tx {
            fees.insert(*tx_hash, proofs.base.fee);
        }
    }

    let outputs = scanner.scan(block).map_err(|e| SyncError::Scan(e.to_string()))?.ignore_additional_timelock();
    let found = outputs.into_iter().map(|output| Found { coinbase: output.transaction() == miner, output }).collect();

    Ok(BlockScan { height, hash, previous, timestamp, found, inputs, fees })
}

fn start_height(wallet: &Shared, tip: u64) -> u64 {
    let mut guard = wallet.lock().expect("wallet lock");
    if guard.state.fresh {
        let height = guard.state.restore_height.max(tip.saturating_sub(FRESH_MARGIN));
        guard.state.reset_scan(height);
        guard.state.fresh = false;
    }

    guard.state.scanned
}
