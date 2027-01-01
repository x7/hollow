use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use monero_wallet::address::{Network, SubaddressIndex};
use monero_wallet::{Scanner, WalletOutput};
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::keys::{self, KeyError, Keys, Mnemonic};
use crate::state::{Hash, Own, WalletState};
use crate::vault::{self, Meta, Vault, VaultError};

pub const ACCOUNT_LOOKAHEAD: u32 = 50;
pub const ADDRESS_LOOKAHEAD: u32 = 200;
pub const EXTENSION: &str = "hollow";

#[derive(Serialize, Deserialize, Zeroize, ZeroizeOnDrop, Default)]
struct Secrets {
    seed: Option<String>,
    polyseed: bool,
    spend: Option<String>,
    view: String,
    spend_pub: String,
}

#[derive(Serialize)]
struct PayloadRef<'a> {
    secrets: &'a Secrets,
    state: &'a WalletState,
}

#[derive(Deserialize)]
struct Payload {
    secrets: Secrets,
    state: WalletState,
}

#[derive(Debug, thiserror::Error)]
pub enum WalletError {
    #[error(transparent)]
    Vault(#[from] VaultError),
    #[error(transparent)]
    Key(#[from] KeyError),
    #[error("A wallet with that name already exists.")]
    Exists,
    #[error("Give the wallet a name.")]
    NoName,
    #[error("The wallet file is damaged.")]
    Damaged,
    #[error("Couldn't save the wallet: {0}")]
    Save(String),
}

pub struct Wallet {
    vault: Vault,
    secrets: Secrets,
    pub keys: Keys,
    pub state: WalletState,
}

pub struct Found {
    pub output: WalletOutput,
    pub coinbase: bool,
}

impl Found {
    // The account and address it was paid to.
    fn address(&self) -> (u32, u32) {
        self.output.subaddress().map(|s| (s.account(), s.address())).unwrap_or((0, 0))
    }
}

pub struct BlockScan {
    pub height: u64,
    pub hash: Hash,
    pub previous: Hash,
    pub timestamp: u64,
    pub found: Vec<Found>,
    pub inputs: Vec<(Hash, Hash)>,
    pub fees: HashMap<Hash, u64>,
}

pub enum Restore {
    Fresh,
    Seed(String),
    Keys { address: String, view: String, spend: Option<String> },
}

pub fn wallet_dir(home: &Path) -> PathBuf {
    home.join("wallets")
}

pub fn file_name(name: &str) -> String {
    let name = name.trim();
    let slug: String = name.chars().map(|c| match c.is_alphanumeric() || c == '-' || c == '_' {
        true => c,
        false => '_',
    }).collect();
    let mut slug = slug.trim_matches('_').to_lowercase();
    if slug.is_empty() {
        slug = name.chars().take(16).map(|c| format!("{:x}", c as u32)).collect::<Vec<_>>().join("-");
    }

    let mut cut = slug.len().min(SLUG_BYTES);
    while !slug.is_char_boundary(cut) {
        cut -= 1;
    }

    format!("{}.{EXTENSION}", &slug[..cut])
}

const SLUG_BYTES: usize = 120;

pub fn list(home: &Path) -> Vec<(PathBuf, Meta)> {
    let dir = wallet_dir(home);
    let read = match std::fs::read_dir(&dir) {
        Ok(read) => read,
        Err(_) => return Vec::new(),
    };
    let mut out: Vec<(PathBuf, Meta)> = read
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == EXTENSION))
        .filter_map(|p| vault::read_meta(&p).ok().map(|m| (p, m)))
        .collect();
    out.sort_by(|a, b| a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase()));

    out
}

impl Wallet {
    pub fn create(home: &Path, name: &str, password: &str, network: Network, restore: Restore, height: Option<u64>) -> Result<(Wallet, Option<Zeroizing<String>>), WalletError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(WalletError::NoName);
        }

        let path = wallet_dir(home).join(file_name(name));
        if path.exists() {
            return Err(WalletError::Exists);
        }

        let fresh = matches!(restore, Restore::Fresh) && height.is_none();
        let (keys, mnemonic, birthday) = match restore {
            Restore::Fresh => {
                let seed = Mnemonic::generate();
                (seed.keys(network), Some(seed), Some(keys::now()))
            }
            Restore::Seed(phrase) => {
                let seed = Mnemonic::restore(&phrase)?;
                let birthday = seed.polyseed.then_some(seed.birthday);
                (seed.keys(network), Some(seed), birthday)
            }
            Restore::Keys { address, view, spend } => (Keys::from_address_and_view(network, &address, &view, spend.as_deref())?, None, None),
        };

        let restore_height = match (height, birthday) {
            (Some(h), _) => h,
            (None, Some(ts)) => keys::height_at(network, ts),
            (None, None) => 1,
        };

        let secrets = Secrets {
            seed: mnemonic.as_ref().map(|m| m.words.to_string()),
            polyseed: mnemonic.as_ref().is_some_and(|m| m.polyseed),
            spend: keys.spend_hex().map(|s| s.to_string()),
            view: keys.view_hex().to_string(),
            spend_pub: keys.spend_pub_hex(),
        };
        let meta = Meta { name: name.to_string(), network: keys::network_name(network).into(), view_only: !keys.can_spend() };
        let vault = Vault::create(&path, meta, password);
        let mut state = WalletState::new(restore_height);
        state.fresh = fresh;
        let wallet = Wallet { vault, secrets, keys, state };
        wallet.save()?;
        let words = mnemonic.map(|m| m.words);

        Ok((wallet, words))
    }

    pub fn open(path: &Path, password: &str) -> Result<Wallet, WalletError> {
        let (vault, plain) = Vault::unlock(path, password)?;
        let payload: Payload = serde_json::from_slice(&plain).map_err(|_| WalletError::Damaged)?;
        let network = keys::network_from(&vault.meta().network);
        let secrets = payload.secrets;
        let keys = Keys::from_hex(network, secrets.spend.as_deref(), &secrets.view, &secrets.spend_pub)?;

        Ok(Wallet { vault, secrets, keys, state: payload.state })
    }

    pub fn encode(&self, state: &WalletState) -> Vec<u8> {
        let plain = Zeroizing::new(serde_json::to_vec(&PayloadRef { secrets: &self.secrets, state }).expect("state serializes"));

        self.vault.seal(&plain)
    }

    pub fn save(&self) -> Result<(), WalletError> {
        let sealed = self.encode(&self.state);

        vault::write_atomic(self.vault.path(), &sealed).map_err(|e| WalletError::Save(e.to_string()))
    }

    pub fn path(&self) -> &Path {
        self.vault.path()
    }

    pub fn name(&self) -> &str {
        &self.vault.meta().name
    }

    pub fn network(&self) -> Network {
        self.keys.network
    }

    pub fn check_password(&self, password: &str) -> bool {
        self.vault.check(password)
    }

    pub fn change_password(&mut self, old: &str, new: &str) -> Result<(), WalletError> {
        if !self.vault.check(old) {
            return Err(WalletError::Vault(VaultError::WrongPassword));
        }

        self.vault.rekey(new);

        self.save()
    }

    pub fn rename(&mut self, name: &str) -> Result<(), WalletError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(WalletError::NoName);
        }

        self.vault.rename(name);

        self.save()
    }

    pub fn seed(&self, password: &str) -> Option<Zeroizing<String>> {
        if !self.vault.check(password) {
            return None;
        }

        self.secrets.seed.as_ref().map(|s| Zeroizing::new(s.clone()))
    }

    pub fn has_seed(&self) -> bool {
        self.secrets.seed.is_some()
    }

    pub fn is_polyseed(&self) -> bool {
        self.secrets.polyseed
    }

    pub fn scanner(&self) -> (Scanner, (u32, u32)) {
        let (issued_accounts, issued_addresses) = self.state.made();
        let (accounts, addresses) = (issued_accounts + ACCOUNT_LOOKAHEAD, issued_addresses + ADDRESS_LOOKAHEAD);
        let mut scanner = Scanner::new(self.keys.view_pair());
        for account in 0..accounts {
            register_account(&mut scanner, account, addresses);
        }

        (scanner, (accounts, addresses))
    }

    // Adds the addresses these payments went to, and says whether any of them is new here.
    pub fn mark_found(&mut self, scans: &[BlockScan]) -> bool {
        let before = self.state.made();
        let mut grew = false;
        for found in scans.iter().flat_map(|s| &s.found) {
            let (account, index) = found.address();
            grew |= self.state.issued(account) <= index;
            self.state.mark_used(account, index);
        }

        if grew {
            self.state.moved_on(before);
        }

        grew
    }

    pub fn apply(&mut self, scan: BlockScan) {
        let (height, hash) = (scan.height, scan.hash);
        self.add_block(scan);
        self.state.push_hash(height, hash);
        self.state.scanned = height + 1;
    }

    // For blocks that were applied before, when fewer addresses were known.
    pub fn apply_again(&mut self, scans: Vec<BlockScan>) {
        let (Some(first), Some(last)) = (scans.first().map(|s| s.height), scans.last().map(|s| s.height)) else { return };
        let coins = self.state.outputs.len();
        for scan in scans {
            self.add_block(scan);
        }

        let Some(mut again) = self.state.again else { return };
        // A coin that only shows up now may be spent in any block after it.
        if self.state.outputs.len() > coins {
            again.end = self.state.scanned;
        }

        // These blocks can have moved the known addresses on once more, and then it starts over.
        if again.next == first {
            again.next = last + 1;
        }

        self.state.again = Some(again).filter(|a| a.next < a.end);
    }

    fn add_block(&mut self, mut scan: BlockScan) {
        let mine: HashMap<Hash, usize> = self.state.outputs.iter().enumerate().filter_map(|(i, o)| o.key_image.map(|k| (k, i))).collect();
        for (image, tx) in &scan.inputs {
            let idx = match mine.get(image) {
                Some(&idx) => idx,
                None => continue,
            };
            let out = &mut self.state.outputs[idx];
            out.spent = Some(*tx);
            out.spent_height = Some(scan.height);
            out.pending = None;
            self.record_tx(*tx, &scan);
        }

        // A sender can give two payments the same key, and spending one burns the other. So a key counts once, with the larger payment of a block.
        let mut seen: HashSet<Hash> = self.state.outputs.iter().map(|o| o.key).collect();
        let mut found_list = std::mem::take(&mut scan.found);
        found_list.sort_by_key(|f| Reverse(f.output.commitment().amount));
        for found in found_list {
            self.add_output(found, &scan, &mut seen);
        }
    }

    fn add_output(&mut self, found: Found, scan: &BlockScan, seen: &mut HashSet<Hash>) {
        let (account, index) = found.address();
        let output = found.output;
        let key = output.key().compress().to_bytes();
        if !seen.insert(key) {
            return;
        }

        let lock = match found.coinbase {
            true => crate::state::COINBASE_LOCK,
            false => crate::state::LOCK_BLOCKS,
        };
        let extra_lock = match output.additional_timelock() {
            monero_wallet::transaction::Timelock::Block(b) => b as u64,
            monero_wallet::transaction::Timelock::Time(_) => u64::MAX,
            monero_wallet::transaction::Timelock::None => 0,
        };
        let key_image = self.keys.key_image(output.key(), output.key_offset());
        let tx = output.transaction();
        self.state.mark_used(account, index);
        self.state.outputs.push(crate::state::Owned {
            blob: hex::encode(output.serialize()),
            tx,
            key,
            key_image,
            height: scan.height,
            amount: output.commitment().amount,
            account,
            index,
            unlock_height: (scan.height + lock).max(extra_lock),
            spent: None,
            spent_height: None,
            pending: None,
            frozen: false,
        });
        self.record_tx(tx, scan);
    }

    fn record_tx(&mut self, tx: Hash, scan: &BlockScan) {
        let info = self.state.txs.entry(hex::encode(tx)).or_default();
        info.height = Some(scan.height);
        info.timestamp = scan.timestamp;
        info.failed = false;
        if let Some(fee) = scan.fees.get(&tx) {
            info.fee = *fee;
        }
    }

    pub fn new_address(&mut self, account: u32, label: &str) -> u32 {
        self.state.mark_used(account, 0);
        let acct = &mut self.state.accounts[account as usize];
        acct.labels.push(label.trim().to_string());

        acct.labels.len() as u32 - 1
    }

    pub fn new_account(&mut self, label: &str) -> u32 {
        self.state.accounts.push(crate::state::Account::new(label.trim()));

        self.state.accounts.len() as u32 - 1
    }

    // Compares keys, not text, because an integrated address spells the same address differently.
    pub fn own_payments(&self, to: &[(String, u64)]) -> Vec<Own> {
        let network = self.network();
        let mut left: Vec<_> = to.iter().filter_map(|(text, amount)| Some((keys::parse_address(network, text).ok()?.spend().compress(), *amount))).collect();
        let mut own = Vec::new();
        for (account, acct) in self.state.accounts.iter().enumerate() {
            for index in 0..acct.labels.len() as u32 + ADDRESS_LOOKAHEAD {
                if left.is_empty() {
                    return own;
                }

                let account = account as u32;
                let key = self.keys.address(account, index).spend().compress();
                left.retain(|(spend, amount)| {
                    let mine = *spend == key;
                    if mine {
                        own.push(Own { account, index, amount: *amount });
                    }

                    !mine
                });
            }
        }

        own
    }

    pub fn unused_address(&mut self, account: u32) -> u32 {
        let issued = self.state.issued(account).max(1);
        for index in 1..issued {
            if !self.state.used(account, index) {
                return index;
            }
        }

        self.new_address(account, "")
    }
}

pub fn register_account(scanner: &mut Scanner, account: u32, addresses: u32) {
    for index in 0..addresses {
        if let Some(sub) = SubaddressIndex::new(account, index) {
            scanner.register_subaddress(sub);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_are_listable() {
        assert_eq!(file_name(" Savings "), "savings.hollow");
        assert_eq!(file_name("Café 2027"), "café_2027.hollow");
        assert_eq!(file_name("家族の貯金"), "家族の貯金.hollow");
        assert_ne!(file_name("家族の貯金"), file_name("储蓄"));
        assert_ne!(file_name("💰"), file_name("🏦"));
        for name in ["家族の貯金", "Кошелёк", "💰", "???", &"長".repeat(300)] {
            let file = file_name(name);
            assert!(Path::new(&file).extension().is_some_and(|x| x == EXTENSION), "{file}");
            assert!(file.len() <= 255, "{file}");
        }
    }
}
