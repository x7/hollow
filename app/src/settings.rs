use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const TOR_PROXY: &str = "socks5h://127.0.0.1:9050";

#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Settings {
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default)]
    pub nodes: BTreeMap<String, String>,
    #[serde(default)]
    pub custom: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub proxy: String,
    #[serde(default = "default_lock")]
    pub autolock_minutes: u32,
    #[serde(default)]
    pub hide_balance: bool,
    #[serde(default)]
    pub accents: bool,
    #[serde(default = "default_suggest")]
    pub suggest_words: bool,
}

fn default_theme() -> String {
    "dark".into()
}

fn default_lock() -> u32 {
    10
}

fn default_suggest() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Settings { theme: default_theme(), nodes: BTreeMap::new(), custom: BTreeMap::new(), proxy: String::new(), autolock_minutes: default_lock(), hide_balance: false, accents: false, suggest_words: true }
    }
}

pub fn presets(network: &str) -> &'static [&'static str] {
    match network {
        "stagenet" => &["http://node.monerodevs.org:38089", "http://stagenet.community.rino.io:38081"],
        "testnet" => &["http://node.monerodevs.org:28089"],
        _ => &[
            "https://xmr-node.cakewallet.com:18081",
            "https://node.sethforprivacy.com:443",
            "https://monero.stackwallet.com:18081",
            "https://xmr.cryptostorm.is:18081",
            "http://node.monerodevs.org:18089",
            "http://nodes.hashvault.pro:18081",
        ],
    }
}

impl Settings {
    pub fn path(home: &Path) -> PathBuf {
        home.join("settings.json")
    }

    pub fn load(home: &Path) -> Settings {
        std::fs::read(Settings::path(home)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self, home: &Path) {
        let bytes = serde_json::to_vec_pretty(self).expect("settings serialize");
        let _ = hollow_core::vault::write_atomic(&Settings::path(home), &bytes);
    }

    pub fn node(&self, network: &str) -> String {
        match self.nodes.get(network) {
            Some(url) => url.clone(),
            None => presets(network)[0].to_string(),
        }
    }

    pub fn proxy(&self) -> Option<String> {
        let trimmed = self.proxy.trim();
        match trimmed.is_empty() {
            true => None,
            false => Some(trimmed.to_string()),
        }
    }

    pub fn choices(&self, network: &str) -> Vec<String> {
        let mut out: Vec<String> = presets(network).iter().map(|s| s.to_string()).collect();
        for url in self.custom.get(network).into_iter().flatten() {
            if !out.contains(url) {
                out.push(url.clone());
            }
        }

        out
    }
}

#[cfg(not(feature = "demo"))]
pub fn home() -> PathBuf {
    if let Some(dir) = std::env::var_os("HOLLOW_HOME") {
        return PathBuf::from(dir);
    }

    place::data_dir()
}

#[cfg(not(feature = "demo"))]
mod place {
    use std::path::PathBuf;

    #[cfg(all(unix, not(target_os = "macos")))]
    pub fn data_dir() -> PathBuf {
        let base = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| user_dir().join(".local/share"));

        base.join("hollow")
    }

    #[cfg(target_os = "macos")]
    pub fn data_dir() -> PathBuf {
        user_dir().join("Library/Application Support/Hollow")
    }

    #[cfg(windows)]
    pub fn data_dir() -> PathBuf {
        let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));

        base.join("Hollow")
    }

    #[cfg(unix)]
    fn user_dir() -> PathBuf {
        std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
    }
}
