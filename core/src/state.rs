use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

pub const LOCK_BLOCKS: u64 = 10;
pub const COINBASE_LOCK: u64 = 60;
const RECENT_HASHES: usize = 128;
// How far the known accounts and addresses can move on before the blocks behind are worth reading again.
const ACCOUNT_SLACK: u32 = 6;
const ADDRESS_SLACK: u32 = 25;

pub type Hash = [u8; 32];

mod hex32 {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8; 32], ser: S) -> Result<S::Ok, S::Error> {
        ser.serialize_str(&hex::encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(de: D) -> Result<[u8; 32], D::Error> {
        let text = String::deserialize(de)?;
        let mut out = [0u8; 32];
        hex::decode_to_slice(&text, &mut out).map_err(serde::de::Error::custom)?;

        Ok(out)
    }
}

mod hex32_opt {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &Option<[u8; 32]>, ser: S) -> Result<S::Ok, S::Error> {
        match bytes {
            Some(b) => ser.serialize_some(&hex::encode(b)),
            None => ser.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(de: D) -> Result<Option<[u8; 32]>, D::Error> {
        let text: Option<String> = Option::deserialize(de)?;
        let text = match text {
            Some(t) => t,
            None => return Ok(None),
        };
        let mut out = [0u8; 32];
        hex::decode_to_slice(&text, &mut out).map_err(serde::de::Error::custom)?;

        Ok(Some(out))
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Owned {
    pub blob: String,
    #[serde(with = "hex32")]
    pub tx: Hash,
    #[serde(with = "hex32")]
    pub key: Hash,
    #[serde(with = "hex32_opt", default)]
    pub key_image: Option<Hash>,
    pub height: u64,
    pub amount: u64,
    pub account: u32,
    pub index: u32,
    pub unlock_height: u64,
    #[serde(with = "hex32_opt", default)]
    pub spent: Option<Hash>,
    #[serde(default)]
    pub spent_height: Option<u64>,
    #[serde(with = "hex32_opt", default)]
    pub pending: Option<Hash>,
    #[serde(default)]
    pub frozen: bool,
}

impl Owned {
    pub fn unspent(&self) -> bool {
        self.spent.is_none() && self.pending.is_none()
    }

    pub fn unlocked(&self, tip: u64) -> bool {
        tip + 1 >= self.unlock_height
    }
}

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct Sent {
    pub to: Vec<(String, u64)>,
    pub amount: u64,
    pub change: u64,
    pub tx_key: String,
    pub account: u32,
    pub created: u64,
    #[serde(default)]
    pub own: Vec<Own>,
}

// The part of a payment that goes to one of this wallet's own addresses.
#[derive(Clone, Copy, Serialize, Deserialize, Debug, PartialEq)]
pub struct Own {
    pub account: u32,
    pub index: u32,
    pub amount: u64,
}

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct TxInfo {
    pub height: Option<u64>,
    pub timestamp: u64,
    pub fee: u64,
    #[serde(default)]
    pub sent: Option<Sent>,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub failed: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Account {
    pub label: String,
    pub labels: Vec<String>,
}

impl Account {
    pub fn new(label: &str) -> Account {
        Account { label: label.to_string(), labels: vec!["Primary address".into()] }
    }
}

// Blocks to read a second time, from next up to but not including end.
#[derive(Clone, Copy, Serialize, Deserialize, Debug, PartialEq)]
pub struct Again {
    pub next: u64,
    pub end: u64,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct WalletState {
    pub restore_height: u64,
    pub scanned: u64,
    #[serde(default)]
    pub recent: Vec<(u64, String)>,
    #[serde(default)]
    pub outputs: Vec<Owned>,
    #[serde(default)]
    pub txs: BTreeMap<String, TxInfo>,
    pub accounts: Vec<Account>,
    #[serde(default)]
    pub tip: u64,
    #[serde(default)]
    pub fresh: bool,
    #[serde(default)]
    pub again: Option<Again>,
    // The accounts and addresses that were known in every block that isn't up for a second read.
    #[serde(default)]
    pub known: Option<(u32, u32)>,
}

impl WalletState {
    pub fn new(restore_height: u64) -> WalletState {
        WalletState {
            restore_height,
            scanned: restore_height,
            recent: Vec::new(),
            outputs: Vec::new(),
            txs: BTreeMap::new(),
            accounts: vec![Account::new("Primary account")],
            tip: 0,
            fresh: false,
            again: None,
            known: Some((1, 1)),
        }
    }

    pub fn reset_scan(&mut self, height: u64) {
        let mut kept: BTreeMap<String, TxInfo> = self.txs.iter().filter(|(_, t)| t.height.is_none() && t.sent.is_some()).map(|(k, v)| (k.clone(), v.clone())).collect();
        // A payment that isn't in a block yet can't be seen by the scan, so keep the coins it spends marked as pending.
        self.outputs.retain(|o| o.pending.is_some_and(|p| kept.contains_key(&hex::encode(p))));
        for out in &self.outputs {
            let key = hex::encode(out.tx);
            if let Some(info) = self.txs.get(&key) {
                kept.insert(key, info.clone());
            }
        }

        self.restore_height = height;
        self.scanned = height;
        self.recent.clear();
        self.txs = kept;
        // The start is settled now, so the first sync of a new wallet must not move it.
        self.fresh = false;
        self.again = None;
        self.known = Some(self.made());
    }

    pub fn block_hash(&self, height: u64) -> Option<Hash> {
        let (_, text) = self.recent.iter().find(|(h, _)| *h == height)?;
        let mut out = [0u8; 32];
        hex::decode_to_slice(text, &mut out).ok()?;

        Some(out)
    }

    pub fn push_hash(&mut self, height: u64, hash: Hash) {
        self.recent.push((height, hex::encode(hash)));
        if self.recent.len() > RECENT_HASHES {
            let extra = self.recent.len() - RECENT_HASHES;
            self.recent.drain(..extra);
        }
    }

    pub fn rollback(&mut self, height: u64) {
        self.outputs.retain(|o| o.height < height);
        for out in self.outputs.iter_mut() {
            if out.spent_height.is_some_and(|h| h >= height) {
                out.pending = out.spent;
                out.spent = None;
                out.spent_height = None;
            }
        }

        let mut drop = Vec::new();
        for (hash, info) in self.txs.iter_mut() {
            if !info.height.is_some_and(|h| h >= height) {
                continue;
            }

            info.height = None;
            if info.sent.is_none() {
                drop.push(hash.clone());
            }
        }

        for hash in drop {
            self.txs.remove(&hash);
        }

        self.recent.retain(|(h, _)| *h < height);
        self.scanned = height.max(self.restore_height);
        self.again = self.again.map(|a| Again { end: a.end.min(self.scanned), ..a }).filter(|a| a.next < a.end);
    }

    // How many accounts there are, and the most addresses made in any one of them.
    pub fn made(&self) -> (u32, u32) {
        let addresses = self.accounts.iter().map(|a| a.labels.len() as u32).max().unwrap_or(1);

        (self.accounts.len() as u32, addresses)
    }

    // A payment to an address this wallet never made means the seed was used before, and an address further on may have been paid in a block that was read already.
    // A few new addresses don't matter, because the scanner watches many more than that.
    pub fn moved_on(&mut self, before: (u32, u32)) {
        let known = self.known.unwrap_or(before);
        let made = self.made();
        self.known = Some(known);
        if made.0.saturating_sub(known.0) < ACCOUNT_SLACK && made.1.saturating_sub(known.1) < ADDRESS_SLACK {
            return;
        }

        self.known = Some(made);
        self.again = Some(Again { next: self.restore_height, end: self.scanned }).filter(|a| a.next < a.end);
    }

    pub fn issued(&self, account: u32) -> u32 {
        self.accounts.get(account as usize).map(|a| a.labels.len() as u32).unwrap_or(0)
    }

    pub fn mark_used(&mut self, account: u32, index: u32) {
        while self.accounts.len() <= account as usize {
            let label = format!("Account #{}", self.accounts.len());
            self.accounts.push(Account::new(&label));
        }

        let acct = &mut self.accounts[account as usize];
        while acct.labels.len() <= index as usize {
            acct.labels.push(String::new());
        }
    }

    pub fn used(&self, account: u32, index: u32) -> bool {
        self.outputs.iter().any(|o| o.account == account && o.index == index)
    }

    pub fn balance(&self, account: u32) -> Balance {
        let tip = self.tip;
        let mut bal = Balance::default();
        for out in self.outputs.iter().filter(|o| o.account == account && o.unspent()) {
            bal.total += out.amount;
            if out.unlocked(tip) {
                bal.unlocked += out.amount;
            }
        }

        let pending = self.txs.iter().filter(|(k, t)| t.height.is_none() && !t.failed && self.holds_coins(k)).filter_map(|(_, t)| t.sent.as_ref());
        for sent in pending {
            if sent.account == account {
                bal.total += sent.change;
            }

            bal.total += sent.own.iter().filter(|o| o.account == account).map(|o| o.amount).sum::<u64>();
        }

        bal
    }

    // When the connection drops mid-send, the payment stays on record but its coins are free again and count in full.
    // Its change and what it pays to this wallet only count while it still holds coins, or the same money would be there twice.
    pub fn holds_coins(&self, tx: &str) -> bool {
        self.outputs.iter().filter_map(|o| o.pending).any(|p| hex::encode(p) == tx)
    }

    pub fn spendable(&self, account: u32) -> Vec<&Owned> {
        let tip = self.tip;

        self.outputs.iter().filter(|o| o.account == account && o.unspent() && !o.frozen && o.unlocked(tip)).collect()
    }

    pub fn history(&self, account: u32) -> Vec<Entry> {
        let mut received: HashMap<Hash, Received> = HashMap::new();
        let mut spent: HashMap<Hash, u64> = HashMap::new();
        for out in self.outputs.iter().filter(|o| o.account == account) {
            let slot = received.entry(out.tx).or_default();
            slot.amount += out.amount;
            slot.indexes.push(out.index);
            slot.required = slot.required.max(out.unlock_height.saturating_sub(out.height));
            if let Some(by) = out.spent.or(out.pending) {
                *spent.entry(by).or_default() += out.amount;
            }
        }

        let mut entries = Vec::new();
        for (key, info) in &self.txs {
            let mut hash = [0u8; 32];
            if hex::decode_to_slice(key, &mut hash).is_err() {
                continue;
            }

            if let Some(entry) = self.entry(account, hash, info, &received, &spent) {
                entries.push(entry);
            }
        }

        entries.sort_by(|a, b| b.sort_key().cmp(&a.sort_key()));

        entries
    }

    fn entry(&self, account: u32, hash: Hash, info: &TxInfo, received: &HashMap<Hash, Received>, spent: &HashMap<Hash, u64>) -> Option<Entry> {
        let Received { amount: got, mut indexes, required } = received.get(&hash).cloned().unwrap_or_default();
        let gave = spent.get(&hash).copied().unwrap_or(0);
        let sent_here = info.sent.as_ref().is_some_and(|s| s.account == account);
        if got == 0 && gave == 0 && !sent_here {
            return None;
        }

        indexes.sort_unstable();
        indexes.dedup();
        let outgoing = gave > 0 || sent_here;
        let amount = match (outgoing, &info.sent) {
            (true, Some(sent)) => sent.amount,
            (true, None) => gave.saturating_sub(got).saturating_sub(info.fee),
            (false, _) => got,
        };
        let confirmations = info.height.map(|h| self.tip.saturating_sub(h) + 1).unwrap_or(0);

        Some(Entry {
            hash,
            height: info.height,
            timestamp: info.timestamp,
            outgoing,
            amount,
            fee: match outgoing {
                true => info.fee,
                false => 0,
            },
            confirmations,
            indexes,
            note: info.note.clone(),
            failed: info.failed,
            to: info.sent.as_ref().map(|s| s.to.clone()).unwrap_or_default(),
            tx_key: info.sent.as_ref().map(|s| s.tx_key.clone()).unwrap_or_default(),
            required: required.max(LOCK_BLOCKS),
            coinbase: required >= COINBASE_LOCK,
        })
    }

    pub fn received_by(&self, account: u32, index: u32) -> u64 {
        self.outputs.iter().filter(|o| o.account == account && o.index == index).map(|o| o.amount).sum()
    }
}

#[derive(Clone, Default)]
struct Received {
    amount: u64,
    indexes: Vec<u32>,
    required: u64,
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Balance {
    pub total: u64,
    pub unlocked: u64,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub hash: Hash,
    pub height: Option<u64>,
    pub timestamp: u64,
    pub outgoing: bool,
    pub amount: u64,
    pub fee: u64,
    pub confirmations: u64,
    pub indexes: Vec<u32>,
    pub note: String,
    pub failed: bool,
    pub to: Vec<(String, u64)>,
    pub tx_key: String,
    pub required: u64,
    pub coinbase: bool,
}

impl Entry {
    fn sort_key(&self) -> (u64, u64) {
        (self.height.unwrap_or(u64::MAX), self.timestamp)
    }

    pub fn pending(&self) -> bool {
        self.height.is_none() && !self.failed
    }

    pub fn locked(&self) -> bool {
        !self.outgoing && self.confirmations < self.required
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn coin(key: u8, tx: u8, amount: u64) -> Owned {
        Owned {
            blob: String::new(),
            tx: [tx; 32],
            key: [key; 32],
            key_image: Some([key ^ 0xff; 32]),
            height: 100,
            amount,
            account: 0,
            index: 0,
            unlock_height: 100 + LOCK_BLOCKS,
            spent: None,
            spent_height: None,
            pending: None,
            frozen: false,
        }
    }

    #[test]
    fn rescan_during_a_send_keeps_its_coins_spent() {
        let mut state = WalletState::new(1);
        state.tip = 500;
        let send = [9u8; 32];
        state.outputs.push(Owned { pending: Some(send), ..coin(1, 7, 5_000) });
        state.outputs.push(coin(2, 8, 700));
        state.txs.insert(hex::encode([7u8; 32]), TxInfo { height: Some(100), ..Default::default() });
        state.txs.insert(hex::encode([8u8; 32]), TxInfo { height: Some(100), ..Default::default() });
        let sent = Sent { amount: 3_000, change: 1_900, account: 0, ..Default::default() };
        state.txs.insert(hex::encode(send), TxInfo { fee: 100, sent: Some(sent), ..Default::default() });
        let before = state.balance(0);
        assert_eq!(before, Balance { total: 2_600, unlocked: 700 });

        state.reset_scan(1);
        // The scan finds both coins again, the way Wallet::add_output adds them.
        for found in [coin(1, 7, 5_000), coin(2, 8, 700)] {
            if !state.outputs.iter().any(|o| o.key == found.key) {
                state.outputs.push(found);
            }
        }

        assert_eq!(state.balance(0), before);
        assert_eq!(state.spendable(0).iter().map(|o| o.amount).collect::<Vec<_>>(), vec![700]);
        assert!(state.history(0).iter().any(|e| e.hash == [7u8; 32] && !e.outgoing && e.amount == 5_000));
    }
}
