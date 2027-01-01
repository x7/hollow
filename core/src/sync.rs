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
const FRESH_MARGIN: u64 = 30;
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
    #[error("The node is at block {0}, but this wallet starts at block {1}. Rescan from an earlier block, or wait if the node is still catching up.")]
    Ahead(String, String),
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
type Fetch = tokio::task::JoinHandle<Result<Vec<ScannableBlock>, SyncError>>;

pub struct Syncer {
    scanner: Option<(Scanner, (u32, u32))>,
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

    pub(crate) fn scanner(&mut self, wallet: &Shared) -> Scanner {
        let guard = wallet.lock().expect("wallet lock");
        let (accounts, addresses) = guard.state.made();
        // Addresses made since the scanner was built can run past the ones it watches.
        if let Some((scanner, _)) = self.scanner.as_ref().filter(|(_, watched)| accounts <= watched.0 && addresses <= watched.1) {
            return scanner.clone();
        }

        let fresh = guard.scanner();
        self.scanner = Some(fresh.clone());

        fresh.0
    }

    pub async fn run(&mut self, node: &Node, wallet: &Shared, progress: &(dyn Fn(Progress) + Send + Sync)) -> Result<bool, SyncError> {
        let tip = node.daemon.latest_block_number().await? as u64;
        self.check_reorg(node, wallet, tip).await?;

        let start = start_height(wallet, tip)?;
        let mut changed = false;
        if start <= tip {
            changed = self.catch_up(node, wallet, start, tip, progress).await?;
        }

        changed |= self.read_again(node, wallet, tip, progress).await?;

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
            fetch_ahead(node, &mut queue, &mut next, tip);
            let job = match queue.pop_front() {
                Some(job) => job,
                None => break,
            };
            let blocks = job.await.map_err(|e| SyncError::Scan(e.to_string()))??;
            let scans = self.scan(wallet, blocks).await?;
            changed |= self.apply(wallet, scans, tip)?;

            let (scanned, again) = {
                let guard = wallet.lock().expect("wallet lock");
                (guard.state.scanned, guard.state.again.is_some())
            };
            let rate = (scanned - start) as f64 / began.elapsed().as_secs_f64().max(0.001);
            // Past the tip means synced, and it isn't while there are blocks to read again.
            let shown = if again { scanned.min(tip) } else { scanned };
            progress(Progress { start, scanned: shown, tip, blocks_per_sec: rate });
            if self.last_save.elapsed() > SAVE_EVERY {
                self.save(wallet)?;
            }
        }

        Ok(changed)
    }

    // Goes over the blocks that were read before the wallet knew how far its addresses go.
    async fn read_again(&mut self, node: &Node, wallet: &Shared, tip: u64, progress: &(dyn Fn(Progress) + Send + Sync)) -> Result<bool, SyncError> {
        let began = Instant::now();
        let mut queue = VecDeque::new();
        let mut next = 0;
        let mut at = None;
        let mut read = 0;
        loop {
            let (start, again) = {
                let guard = wallet.lock().expect("wallet lock");
                (guard.state.restore_height, guard.state.again)
            };
            let Some(again) = again else { break };
            if at != Some(again.next) {
                queue.clear();
                next = again.next;
            }

            fetch_ahead(node, &mut queue, &mut next, tip.min(again.end - 1));
            let Some(job) = queue.pop_front() else { break };
            let blocks = job.await.map_err(|e| SyncError::Scan(e.to_string()))??;
            let scans = self.scan(wallet, blocks).await?;
            let done = scans.last().map(|s| s.height + 1);
            read += scans.len();
            at = done;
            wallet.lock().expect("wallet lock").apply_again(scans);

            let rate = read as f64 / began.elapsed().as_secs_f64().max(0.001);
            progress(Progress { start, scanned: done.unwrap_or(start).min(tip), tip, blocks_per_sec: rate });
            if self.last_save.elapsed() > SAVE_EVERY {
                self.save(wallet)?;
            }
        }

        Ok(read > 0)
    }

    // A payment to an address this wallet didn't know yet moves the watched range on, and these same blocks can hold one past the old range.
    // So they are read again until they bring no new address.
    pub(crate) async fn scan(&mut self, wallet: &Shared, blocks: Vec<ScannableBlock>) -> Result<Vec<BlockScan>, SyncError> {
        loop {
            let scanner = self.scanner(wallet);
            let batch = blocks.clone();
            let scans = tokio::task::spawn_blocking(move || scan_blocks(&scanner, batch)).await.map_err(|e| SyncError::Scan(e.to_string()))??;
            if !wallet.lock().expect("wallet lock").mark_found(&scans) {
                return Ok(scans);
            }

            self.scanner = None;
        }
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
            guard.apply(scan);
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

fn fetch_ahead(node: &Node, queue: &mut VecDeque<Fetch>, next: &mut u64, last: u64) {
    while queue.len() < IN_FLIGHT && *next <= last {
        let end = (*next + BATCH - 1).min(last);
        queue.push_back(spawn_fetch(node.clone(), *next, end));
        *next = end + 1;
    }
}

fn spawn_fetch(node: Node, start: u64, end: u64) -> Fetch {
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

fn start_height(wallet: &Shared, tip: u64) -> Result<u64, SyncError> {
    let mut guard = wallet.lock().expect("wallet lock");
    if guard.state.fresh {
        let now = crate::keys::height_at(guard.network(), crate::keys::now());
        let height = fresh_start(guard.state.restore_height, now, tip);
        guard.state.reset_scan(height);
    }

    // A wallet that has read nothing yet and starts above the chain isn't up to date. It just can't see any payment.
    let state = &guard.state;
    if state.scanned > tip + 1 && state.scanned == state.restore_height {
        return Err(SyncError::Ahead(crate::amount::group(tip), crate::amount::group(state.scanned)));
    }

    Ok(state.scanned)
}

// The first connection can come long after the wallet was made, and its address may have been paid in between.
// Both heights are estimates with the same offset, so only the blocks between them count. A quarter more covers blocks that came faster than usual.
fn fresh_start(created: u64, now: u64, tip: u64) -> u64 {
    let age = now.saturating_sub(created);

    created.max(tip.saturating_sub(age + age / 4 + FRESH_MARGIN))
}

#[cfg(test)]
mod tests {
    use monero_wallet::address::Network;

    use super::*;
    use crate::keys;
    use crate::wallet::Restore;

    #[test]
    fn new_wallet_scans_from_when_it_was_made() {
        let dir = std::env::temp_dir().join(format!("hollow-first-sync-{}", std::process::id()));
        let (wallet, _) = Wallet::create(&dir, "Offline", "long enough", Network::Mainnet, Restore::Fresh, None).unwrap();
        let shared: Shared = Arc::new(Mutex::new(wallet));
        let tip = keys::height_at(Network::Mainnet, keys::now()) + 50_000;
        let first_sync = |days: u64| {
            let mut guard = shared.lock().unwrap();
            guard.state.reset_scan(keys::height_at(Network::Mainnet, keys::now() - days * 86_400));
            guard.state.fresh = true;
            drop(guard);

            start_height(&shared, tip).unwrap()
        };
        let starts = [0, 1, 3, 30].map(|days| (days, first_sync(days)));
        std::fs::remove_dir_all(&dir).unwrap();

        for (days, start) in starts {
            let made = tip - days * 720;
            assert!(start < made, "made {days} days before the first sync at block {made}, scan starts at {start}");
            assert!(made - start <= days * 180 + 32, "made {days} days before the first sync, scan starts {} blocks early", made - start);
        }

        assert!(!shared.lock().unwrap().state.fresh);
    }

    #[test]
    fn rescan_before_the_first_sync_is_kept() {
        let dir = std::env::temp_dir().join(format!("hollow-early-rescan-{}", std::process::id()));
        let (wallet, _) = Wallet::create(&dir, "Eager", "long enough", Network::Mainnet, Restore::Fresh, None).unwrap();
        let shared: Shared = Arc::new(Mutex::new(wallet));
        let tip = keys::height_at(Network::Mainnet, keys::now()) + 720 * 3;
        let starts = [1, 3, 5, 14, 400].map(|days| {
            let picked = tip - days * 720;
            let mut guard = shared.lock().unwrap();
            guard.state.fresh = true;
            guard.state.reset_scan(picked);
            drop(guard);

            (days, picked, start_height(&shared, tip).unwrap())
        });
        std::fs::remove_dir_all(&dir).unwrap();

        for (days, picked, start) in starts {
            assert_eq!(start, picked, "picked a block {days} days back, scan starts {} blocks after it", start.saturating_sub(picked));
        }
    }

    #[test]
    fn starting_above_the_chain_is_not_synced() {
        let dir = std::env::temp_dir().join(format!("hollow-above-tip-{}", std::process::id()));
        let (wallet, _) = Wallet::create(&dir, "Typo", "long enough", Network::Mainnet, Restore::Fresh, Some(38_000_000)).unwrap();
        let shared: Shared = Arc::new(Mutex::new(wallet));
        let start = |height: u64, scanned: u64| {
            let mut guard = shared.lock().unwrap();
            guard.state.reset_scan(height);
            guard.state.scanned = scanned;
            drop(guard);

            start_height(&shared, 3_800_000)
        };
        let typo = start(38_000_000, 38_000_000);
        let next = start(3_800_001, 3_800_001);
        let past = start(3_700_000, 3_700_000);
        let behind = start(3_700_000, 3_800_500);
        std::fs::remove_dir_all(&dir).unwrap();

        let text = typo.expect_err("nothing can be found from there").to_string();
        assert!(text.contains("3,800,000") && text.contains("38,000,000"), "{text}");
        assert_eq!(next.unwrap(), 3_800_001);
        assert_eq!(past.unwrap(), 3_700_000);
        assert_eq!(behind.unwrap(), 3_800_500, "a node a little behind is fine for a wallet that has scanned");
    }
}
