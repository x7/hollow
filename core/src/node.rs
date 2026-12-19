use std::time::Duration;

use monero_daemon_rpc::prelude::*;
use serde::Deserialize;

#[derive(Debug, thiserror::Error)]
pub enum NodeError {
    #[error("Couldn't reach the node: {0}")]
    Unreachable(String),
    #[error("The node answered with something unexpected: {0}")]
    Bad(String),
    #[error("This node is on {0}, but the wallet is on {1}.")]
    WrongNetwork(String, String),
}

impl From<InterfaceError> for NodeError {
    fn from(err: InterfaceError) -> NodeError {
        match err {
            InterfaceError::InterfaceError(msg) => NodeError::Unreachable(msg),
            InterfaceError::InternalError(msg) | InterfaceError::InvalidInterface(msg) => NodeError::Bad(msg),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Transport {
    client: reqwest::Client,
    base: String,
    user: Option<(String, String)>,
}

impl Transport {
    pub fn new(url: &str, proxy: Option<&str>) -> Result<Transport, NodeError> {
        let (base, user) = split_auth(&normalize(url));
        let mut builder = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(120))
            .pool_max_idle_per_host(8)
            .user_agent("hollow");
        if let Some(proxy) = proxy.filter(|p| !p.trim().is_empty()) {
            let proxy = reqwest::Proxy::all(proxy.trim()).map_err(|e| NodeError::Bad(format!("proxy: {e}")))?;
            builder = builder.proxy(proxy);
        }

        let client = builder.build().map_err(|e| NodeError::Bad(e.to_string()))?;

        Ok(Transport { client, base, user })
    }

    async fn send(&self, route: &str, body: Vec<u8>, limit: Option<usize>) -> Result<Vec<u8>, InterfaceError> {
        let url = format!("{}/{}", self.base, route.trim_start_matches('/'));
        let mut req = self.client.post(&url).body(body);
        if !route.ends_with(".bin") {
            req = req.header("Content-Type", "application/json");
        }

        if let Some((user, pass)) = &self.user {
            req = req.basic_auth(user, Some(pass));
        }

        let mut resp = req.send().await.map_err(|e| InterfaceError::InterfaceError(short_err(&e)))?;
        if !resp.status().is_success() {
            return Err(InterfaceError::InterfaceError(format!("HTTP {}", resp.status())));
        }

        let mut out = Vec::new();
        while let Some(chunk) = resp.chunk().await.map_err(|e| InterfaceError::InterfaceError(short_err(&e)))? {
            out.extend_from_slice(&chunk);
            if limit.is_some_and(|max| out.len() > max) {
                return Err(InterfaceError::InvalidInterface("response too large".into()));
            }
        }

        Ok(out)
    }

    pub async fn json(&self, route: &str, body: &str) -> Result<serde_json::Value, NodeError> {
        let raw = self.send(route, body.as_bytes().to_vec(), Some(8 * 1024 * 1024)).await?;

        serde_json::from_slice(&raw).map_err(|e| NodeError::Bad(e.to_string()))
    }
}

impl HttpTransport for Transport {
    fn post(&self, route: &str, body: Vec<u8>, response_size_limit: Option<usize>) -> impl Send + Future<Output = Result<Vec<u8>, InterfaceError>> {
        let this = self.clone();
        let route = route.to_string();

        async move { this.send(&route, body, response_size_limit).await }
    }
}

fn short_err(err: &reqwest::Error) -> String {
    if err.is_timeout() {
        return "timed out".into();
    }

    if err.is_connect() {
        return "connection refused or unreachable".into();
    }

    let mut text = err.to_string();
    let mut source = std::error::Error::source(err);
    while let Some(inner) = source {
        text = inner.to_string();
        source = inner.source();
    }

    text
}

pub fn normalize(url: &str) -> String {
    let trimmed = url.trim().trim_end_matches('/');
    if trimmed.contains("://") {
        return trimmed.to_string();
    }

    let onion = trimmed.contains(".onion") || trimmed.starts_with("127.") || trimmed.starts_with("localhost") || trimmed.starts_with("192.168.") || trimmed.starts_with("10.");
    match onion {
        true => format!("http://{trimmed}"),
        false => format!("https://{trimmed}"),
    }
}

fn split_auth(url: &str) -> (String, Option<(String, String)>) {
    let (scheme, rest) = match url.split_once("://") {
        Some(parts) => parts,
        None => return (url.to_string(), None),
    };
    let (creds, host) = match rest.rsplit_once('@') {
        Some(parts) => parts,
        None => return (url.to_string(), None),
    };
    let (user, pass) = creds.split_once(':').unwrap_or((creds, ""));

    (format!("{scheme}://{host}"), Some((user.to_string(), pass.to_string())))
}

pub fn is_local(url: &str) -> bool {
    let host = normalize(url);
    let host = host.split("://").nth(1).unwrap_or("");

    host.starts_with("127.") || host.starts_with("localhost") || host.starts_with("[::1]") || host.contains(".onion") || host.contains(".i2p")
}

pub fn is_plain_http(url: &str) -> bool {
    normalize(url).starts_with("http://")
}

#[derive(Clone, Debug, Default)]
pub struct Info {
    pub height: u64,
    pub target: u64,
    pub network: String,
    pub synchronized: bool,
    pub version: String,
    pub pool: u64,
    pub difficulty: u64,
}

#[derive(Deserialize)]
struct RawInfo {
    height: u64,
    #[serde(default)]
    target_height: u64,
    #[serde(default)]
    nettype: String,
    #[serde(default)]
    synchronized: bool,
    #[serde(default)]
    version: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    tx_pool_size: u64,
    #[serde(default)]
    difficulty: u64,
}

#[derive(Clone)]
pub struct Node {
    pub daemon: MoneroDaemon<Transport>,
    transport: Transport,
    pub url: String,
}

impl Node {
    pub async fn connect(url: &str, proxy: Option<&str>) -> Result<Node, NodeError> {
        let transport = Transport::new(url, proxy)?;
        let daemon = MoneroDaemon::new(transport.clone()).await?;

        Ok(Node { daemon, transport, url: normalize(url) })
    }

    pub async fn tip(&self) -> Result<u64, NodeError> {
        Ok(self.daemon.latest_block_number().await? as u64)
    }

    pub async fn info(&self) -> Result<Info, NodeError> {
        let value = self.transport.json("get_info", "{}").await?;
        let raw: RawInfo = serde_json::from_value(value).map_err(|e| NodeError::Bad(e.to_string()))?;
        if raw.status != "OK" {
            return Err(NodeError::Bad(raw.status));
        }

        Ok(Info { height: raw.height, target: raw.target_height, network: raw.nettype, synchronized: raw.synchronized, version: raw.version, pool: raw.tx_pool_size, difficulty: raw.difficulty })
    }

    pub async fn check_network(&self, expected: &str) -> Result<Info, NodeError> {
        let info = self.info().await?;
        let net = match info.network.as_str() {
            "fakechain" => "mainnet",
            other => other,
        };
        if !net.is_empty() && net != expected {
            return Err(NodeError::WrongNetwork(info.network.clone(), expected.to_string()));
        }

        Ok(info)
    }

    pub async fn pool(&self) -> Result<Vec<[u8; 32]>, NodeError> {
        let value = self.transport.json("get_transaction_pool_hashes", "{}").await?;
        let list = value.get("tx_hashes").and_then(|v| v.as_array()).cloned().unwrap_or_default();
        let mut out = Vec::with_capacity(list.len());
        for item in list.iter().filter_map(|v| v.as_str()) {
            let mut hash = [0u8; 32];
            if hex::decode_to_slice(item, &mut hash).is_ok() {
                out.push(hash);
            }
        }

        Ok(out)
    }
}
