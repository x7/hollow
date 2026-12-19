use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use hollow_core::node::{Info, Node};

use crate::app::Ctx;

type Outcome = Result<(Info, u64), String>;

const EVERY: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct Network {
    key: Option<(String, Option<String>, String)>,
    rx: Option<Receiver<Outcome>>,
    last: Option<Instant>,
    pub result: Option<Outcome>,
}

impl Network {
    pub fn latency(&self) -> Option<u64> {
        self.result.as_ref()?.as_ref().ok().map(|(_, ms)| *ms)
    }

    fn receive(&mut self) {
        let Some(rx) = &self.rx else { return };
        match rx.try_recv() {
            Ok(res) => self.result = Some(res),
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => self.result = Some(Err("Node check stopped".into())),
        }

        self.rx = None;
    }

    #[cfg(feature = "demo")]
    pub fn fixed(info: Info, ms: u64) -> Network {
        Network { result: Some(Ok((info, ms))), ..Default::default() }
    }
}

pub fn watch(ctx: &egui::Context, cx: &mut Ctx, network: &str) {
    if cfg!(feature = "demo") {
        return;
    }

    let key = (cx.settings.node(network), cx.settings.proxy(), network.to_owned());
    if cx.net.key.as_ref() != Some(&key) {
        cx.net = Network { key: Some(key.clone()), ..Default::default() };
    }

    cx.net.receive();
    if cx.net.rx.is_some() || cx.net.last.is_some_and(|t| t.elapsed() < EVERY) {
        return;
    }

    cx.net.last = Some(Instant::now());
    let (tx, rx) = channel();
    cx.net.rx = Some(rx);
    let (url, proxy, net) = key;
    let ctx = ctx.clone();
    cx.rt.spawn(async move {
        let check = async {
            let node = Node::connect(&url, proxy.as_deref()).await.map_err(|e| e.to_string())?;
            let start = Instant::now();
            let info = node.check_network(&net).await.map_err(|e| e.to_string())?;

            Ok((info, start.elapsed().as_millis() as u64))
        };
        let _ = tx.send(tokio::time::timeout(Duration::from_secs(25), check).await.unwrap_or_else(|_| Err("Node timed out".into())));
        ctx.request_repaint();
    });
}
