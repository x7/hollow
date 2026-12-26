use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hollow_core::keys;
use hollow_core::node::Node;
use hollow_core::send::{self, Draft, Prepared, TransferError};
use hollow_core::state::Hash;
use hollow_core::sync::{Progress, Shared, Syncer};
use hollow_core::wallet::Wallet;
use tokio::runtime::Handle;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use zeroize::Zeroizing;

use crate::wallet::Job;

const IDLE: Duration = Duration::from_secs(20);
const RETRY: Duration = Duration::from_secs(8);

pub enum Cmd {
    Refresh,
    Prepare(Draft),
    Submit(Box<Prepared>, Zeroizing<String>),
    Rescan(u64),
    Node(String, Option<String>),
    Erase(Zeroizing<String>, Sender<Job>),
    Close,
}

pub enum Reply {
    Prepared(Result<Box<Prepared>, TransferError>),
    Submitted(Result<Hash, String>),
}

#[derive(Clone, Default, PartialEq)]
pub enum Conn {
    #[default]
    Connecting,
    Online,
    Offline(String),
}

#[derive(Clone, Default)]
pub struct Status {
    pub conn: Conn,
    pub progress: Progress,
    pub syncing: bool,
    pub error: Option<String>,
    pub node: String,
    pub node_height: u64,
    pub rev: u64,
    pub busy: bool,
}

#[derive(Clone, PartialEq)]
pub enum Live {
    Synced,
    Syncing(f32),
    Connecting,
    Trouble(&'static str, String),
    Locked(Option<u32>),
}

impl Status {
    pub fn live(&self) -> Live {
        if let Conn::Offline(why) = &self.conn {
            return Live::Trouble("Offline, retrying", why.clone());
        }

        if let Some(why) = &self.error {
            return Live::Trouble("Sync error", why.clone());
        }

        let p = &self.progress;
        if self.conn == Conn::Connecting || p.tip == 0 {
            return Live::Connecting;
        }

        if p.scanned > p.tip {
            return Live::Synced;
        }

        let span = (p.tip + 1).saturating_sub(p.start).max(1);

        Live::Syncing(p.scanned.saturating_sub(p.start) as f32 / span as f32)
    }

    pub fn caught_up(&self) -> bool {
        self.conn == Conn::Online && self.progress.tip > 0 && self.progress.scanned > self.progress.tip
    }
}

pub struct Session {
    pub wallet: Shared,
    status: Arc<Mutex<Status>>,
    erased: Arc<AtomicBool>,
    cmds: UnboundedSender<Cmd>,
    replies: Receiver<Reply>,
}

impl Session {
    pub fn start(rt: &Handle, ctx: egui::Context, wallet: Wallet, url: String, proxy: Option<String>) -> Session {
        let network = keys::network_name(wallet.network()).to_string();
        let wallet: Shared = Arc::new(Mutex::new(wallet));
        let status = Arc::new(Mutex::new(Status { node: url.clone(), ..Default::default() }));
        let (cmds, rx) = unbounded_channel();
        let (reply_tx, replies) = channel();
        let erased = Arc::new(AtomicBool::new(false));
        let worker = Worker { wallet: wallet.clone(), status: status.clone(), erased: erased.clone(), rx, replies: reply_tx, ctx, url, proxy, network, node: None, syncer: Syncer::new() };
        rt.spawn(worker.run());

        Session { wallet, status, erased, cmds, replies }
    }

    #[cfg(feature = "demo")]
    pub fn fixed(wallet: Wallet, status: Status) -> Session {
        let (cmds, _) = unbounded_channel();
        let (_, replies) = channel();

        Session { wallet: Arc::new(Mutex::new(wallet)), status: Arc::new(Mutex::new(status)), erased: Arc::default(), cmds, replies }
    }

    #[cfg(all(test, feature = "demo"))]
    pub fn set(&self, status: Status) {
        *self.status.lock().expect("status") = status;
    }

    pub fn send(&self, cmd: Cmd) {
        let _ = self.cmds.send(cmd);
    }

    pub fn poll(&self) -> Option<Reply> {
        self.replies.try_recv().ok()
    }

    pub fn status(&self) -> Status {
        self.status.lock().expect("status").clone()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.cmds.send(Cmd::Close);
        let Ok(wallet) = self.wallet.lock() else { return };
        if !self.erased.load(Ordering::SeqCst) {
            let _ = wallet.save();
        }
    }
}

struct Worker {
    wallet: Shared,
    status: Arc<Mutex<Status>>,
    erased: Arc<AtomicBool>,
    rx: UnboundedReceiver<Cmd>,
    replies: Sender<Reply>,
    ctx: egui::Context,
    url: String,
    proxy: Option<String>,
    network: String,
    node: Option<Node>,
    syncer: Syncer,
}

impl Worker {
    fn update(&self, edit: impl FnOnce(&mut Status)) {
        edit(&mut self.status.lock().expect("status"));
        self.ctx.request_repaint();
    }

    async fn run(mut self) {
        let mut queued: Option<Cmd> = None;
        loop {
            if queued.is_none() {
                queued = self.cycle().await;
            }

            let cmd = match queued.take() {
                Some(cmd) => Some(cmd),
                None => self.wait().await,
            };
            if !self.handle(cmd).await {
                break;
            }
        }

        if !self.erased.load(Ordering::SeqCst) {
            let _ = self.syncer.save(&self.wallet);
        }
    }

    async fn wait(&mut self) -> Option<Cmd> {
        let delay = match self.node.is_some() {
            true => IDLE,
            false => RETRY,
        };

        tokio::time::timeout(delay, self.rx.recv()).await.unwrap_or(Some(Cmd::Refresh))
    }

    async fn cycle(&mut self) -> Option<Cmd> {
        if self.node.is_none() {
            self.connect().await;
        }

        let node = self.node.clone()?;
        self.update(|s| s.syncing = true);
        let status = self.status.clone();
        let ctx = self.ctx.clone();
        let report = move |p: Progress| {
            let mut s = status.lock().expect("status");
            s.progress = p;
            s.error = None;
            s.rev += 1;
            ctx.request_repaint();
        };
        let outcome = tokio::select! {
            res = self.syncer.run(&node, &self.wallet, &report) => Ok(res),
            cmd = self.rx.recv() => Err(cmd),
        };
        self.update(|s| s.syncing = false);
        match outcome {
            Ok(res) => {
                self.finish_sync(res);
                None
            }
            Err(cmd) => Some(cmd.unwrap_or(Cmd::Close)),
        }
    }

    fn finish_sync(&mut self, res: Result<bool, hollow_core::sync::SyncError>) {
        match res {
            Ok(_) => self.update(|s| {
                s.error = None;
                s.rev += 1;
            }),
            Err(err) => {
                let msg = err.to_string();
                if matches!(err, hollow_core::sync::SyncError::Node(_)) {
                    self.node = None;
                    self.update(|s| s.conn = Conn::Offline(msg.clone()));
                }

                self.update(|s| s.error = Some(msg));
            }
        }
    }

    async fn connect(&mut self) {
        self.update(|s| s.conn = Conn::Connecting);
        let attempt = async {
            let node = Node::connect(&self.url, self.proxy.as_deref()).await?;
            let info = node.check_network(&self.network).await?;
            Ok::<_, hollow_core::node::NodeError>((node, info))
        };
        match tokio::time::timeout(Duration::from_secs(30), attempt).await {
            Ok(Ok((node, info))) => {
                self.node = Some(node);
                self.update(|s| {
                    s.conn = Conn::Online;
                    s.node_height = info.height;
                });
            }
            Ok(Err(err)) => self.update(|s| s.conn = Conn::Offline(err.to_string())),
            Err(_) => self.update(|s| s.conn = Conn::Offline("Timed out connecting to the node.".into())),
        }
    }

    async fn handle(&mut self, cmd: Option<Cmd>) -> bool {
        let cmd = match cmd {
            Some(cmd) => cmd,
            None => return false,
        };
        match cmd {
            Cmd::Refresh => true,
            Cmd::Close => false,
            Cmd::Prepare(draft) => {
                self.prepare(draft).await;
                true
            }
            Cmd::Submit(prepared, password) => {
                self.submit(*prepared, password).await;
                true
            }
            Cmd::Rescan(height) => {
                self.rescan(height);
                true
            }
            Cmd::Node(url, proxy) => {
                self.url = url.clone();
                self.proxy = proxy;
                self.node = None;
                self.update(|s| s.node = url);
                true
            }
            Cmd::Erase(password, tx) => {
                let res = self.erase(&password);
                let keep_going = res.is_err();
                let _ = tx.send(Job::Removed(res));
                self.ctx.request_repaint();
                keep_going
            }
        }
    }

    fn reply(&self, reply: Reply) {
        let _ = self.replies.send(reply);
        self.ctx.request_repaint();
    }

    fn erase(&self, password: &str) -> Result<(), String> {
        let guard = self.wallet.lock().expect("wallet lock");
        if !guard.check_password(password) {
            return Err("Wrong password.".into());
        }

        std::fs::remove_file(guard.path()).map_err(|e| e.to_string())?;
        self.erased.store(true, Ordering::SeqCst);

        Ok(())
    }

    async fn prepare(&mut self, draft: Draft) {
        let node = match self.node.clone() {
            Some(node) => node,
            None => return self.reply(Reply::Prepared(Err(TransferError::Node(OFFLINE.into())))),
        };
        self.update(|s| s.busy = true);
        let res = send::prepare(&node, &self.wallet, draft).await;
        self.update(|s| s.busy = false);
        self.reply(Reply::Prepared(res.map(Box::new)));
    }

    async fn submit(&mut self, prepared: Prepared, password: Zeroizing<String>) {
        let node = match self.node.clone() {
            Some(node) => node,
            None => return self.reply(Reply::Submitted(Err(format!("{OFFLINE} Nothing was sent.")))),
        };
        self.update(|s| s.busy = true);
        let res = send::submit(&node, &self.wallet, prepared, &password).await;
        drop(password);
        self.update(|s| {
            s.busy = false;
            s.rev += 1;
        });
        self.reply(Reply::Submitted(res.map_err(|e| submit_text(&e))));
    }

    fn rescan(&mut self, height: u64) {
        {
            let mut guard = self.wallet.lock().expect("wallet lock");
            guard.state.reset_scan(height);
        }

        self.syncer.reset();
        let _ = self.syncer.save(&self.wallet);
        self.update(|s| {
            s.rev += 1;
            s.progress = Progress { start: height, scanned: height, tip: s.progress.tip, blocks_per_sec: 0.0 };
        });
    }
}

#[cfg(test)]
mod tests {
    use hollow_core::Network;
    use hollow_core::wallet::Restore;

    use super::*;

    #[test]
    fn removed_wallet_stays_removed() {
        let dir = std::env::temp_dir().join(format!("hollow-erase-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (wallet, _) = Wallet::create(&dir, "Throwaway", "long enough", Network::Mainnet, Restore::Fresh, None).unwrap();
        let path = wallet.path().to_path_buf();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let session = Session::start(rt.handle(), egui::Context::default(), wallet, "http://127.0.0.1:9".into(), None);

        assert!(erase(&session, "wrong one").is_err());
        assert!(path.exists());
        assert!(erase(&session, "long enough").is_ok());
        drop(session);
        drop(rt);
        let left = path.exists();
        std::fs::remove_dir_all(&dir).unwrap();

        assert!(!left);
    }

    fn erase(session: &Session, password: &str) -> Result<(), String> {
        let (tx, rx) = channel();
        session.send(Cmd::Erase(Zeroizing::new(password.into()), tx));
        match rx.recv().unwrap() {
            Job::Removed(res) => res,
            _ => panic!("unexpected reply"),
        }
    }
}

const OFFLINE: &str = "Not connected to a node. Hollow keeps trying on its own, or you can pick another node in Settings.";

fn submit_text(err: &TransferError) -> String {
    match err {
        TransferError::Build(_) => "Couldn't sign the transaction. Nothing was sent.".into(),
        TransferError::Rejected(_) | TransferError::Password => format!("{err} Nothing was sent."),
        _ => err.to_string(),
    }
}
