// SPDX-License-Identifier: GPL-3.0-or-later
//! 通道内部共享状态：谁连上了、走的哪条路径、有哪些地址、以及每个对端的回退策略。
//!
//! 状态全部用短临界区的同步锁保护，任何持锁路径都不跨 `await`；等待连接时用的是 `watch` 版本
//! 号（见 [`crate::wait`]），不是 sleep，所以测试里没有魔法数字的休眠。

use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use libp2p::{Multiaddr, PeerId, multiaddr::Protocol};
use meshline_core::NodeId;
use tokio::sync::{mpsc, watch};

mod io;
mod paths;

use crate::identity::{IdentityError, peer_id_of};
use crate::plan::Path;
use crate::policy::{PathPolicy, Trigger};

/// 驱动循环收到的命令。
#[derive(Debug)]
pub(crate) enum Command {
    /// 拨一个地址。
    Dial(Multiaddr),
}

/// 通道与驱动循环共享的状态。
pub(crate) struct Shared {
    local_node: NodeId,
    local_peer: PeerId,
    started: Instant,
    max_frame: usize,
    nodes: Mutex<HashMap<PeerId, NodeId>>,
    addrs: Mutex<HashMap<PeerId, Vec<Multiaddr>>>,
    paths: Mutex<HashMap<PeerId, Path>>,
    policies: Mutex<HashMap<PeerId, PathPolicy>>,
    connected: Mutex<HashSet<PeerId>>,
    listens: Mutex<Vec<Multiaddr>>,
    externals: Mutex<Vec<Multiaddr>>,
    version: watch::Sender<u64>,
    commands: mpsc::UnboundedSender<Command>,
    dials: AtomicU64,
    relay_uses: AtomicU64,
    triggers: Mutex<Vec<(PeerId, Trigger)>>,
}

impl Shared {
    pub(crate) fn new(
        local_node: NodeId,
        local_peer: PeerId,
        max_frame: usize,
        commands: mpsc::UnboundedSender<Command>,
    ) -> Arc<Self> {
        let (version, _) = watch::channel(0u64);
        Arc::new(Self {
            local_node,
            local_peer,
            started: Instant::now(),
            max_frame,
            nodes: Mutex::new(HashMap::new()),
            addrs: Mutex::new(HashMap::new()),
            paths: Mutex::new(HashMap::new()),
            policies: Mutex::new(HashMap::new()),
            connected: Mutex::new(HashSet::new()),
            listens: Mutex::new(Vec::new()),
            externals: Mutex::new(Vec::new()),
            version,
            commands,
            dials: AtomicU64::new(0),
            relay_uses: AtomicU64::new(0),
            triggers: Mutex::new(Vec::new()),
        })
    }

    pub(crate) fn local_node(&self) -> NodeId {
        self.local_node
    }

    pub(crate) fn local_peer_base58(&self) -> String {
        self.local_peer.to_base58()
    }

    pub(crate) fn max_frame(&self) -> usize {
        self.max_frame
    }

    pub(crate) fn now(&self) -> Duration {
        self.started.elapsed()
    }

    pub(crate) fn version(&self) -> watch::Receiver<u64> {
        self.version.subscribe()
    }

    /// 登记一个对端地址（通道自有的 multiaddr 编码）。
    pub(crate) fn register(&self, node: NodeId, addr: Multiaddr) -> Result<(), IdentityError> {
        let peer = peer_id_of(node)?;
        self.nodes.lock().expect("state lock").insert(peer, node);
        self.learn_addrs(peer, vec![addr]);
        Ok(())
    }

    pub(crate) fn learn_addrs(&self, peer: PeerId, addrs: Vec<Multiaddr>) {
        let mut all = self.addrs.lock().expect("state lock");
        let entry = all.entry(peer).or_default();
        let before = entry.len();
        for addr in addrs {
            if !entry.contains(&addr) {
                entry.push(addr);
            }
        }
        let changed = entry.len() != before;
        drop(all);
        if changed {
            self.bump();
        }
    }

    pub(crate) fn candidates(&self, peer: PeerId, path: Path) -> Vec<Multiaddr> {
        self.addrs
            .lock()
            .expect("state lock")
            .get(&peer)
            .map(|list| {
                list.iter()
                    .filter(|addr| is_relayed(addr) == (path == Path::Relay))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(crate) fn has_relay_path(&self, peer: PeerId) -> bool {
        !self.candidates(peer, Path::Relay).is_empty()
    }

    pub(crate) fn is_connected(&self, peer: PeerId) -> bool {
        self.connected.lock().expect("state lock").contains(&peer)
    }

    pub(crate) fn mark_connected(&self, peer: PeerId) {
        if self.connected.lock().expect("state lock").insert(peer) {
            self.bump();
        }
    }

    pub(crate) fn mark_disconnected(&self, peer: PeerId) {
        if self.connected.lock().expect("state lock").remove(&peer) {
            self.bump();
        }
    }

    fn bump(&self) {
        self.version
            .send_modify(|value| *value = value.wrapping_add(1));
    }
}

fn push_unique(list: &mut Vec<Multiaddr>, addr: Multiaddr) -> bool {
    if list.contains(&addr) {
        return false;
    }
    list.push(addr);
    true
}

/// 地址是否要经中继（含 `/p2p-circuit`）。
pub(crate) fn is_relayed(addr: &Multiaddr) -> bool {
    addr.iter()
        .any(|protocol| matches!(protocol, Protocol::P2pCircuit))
}

#[cfg(test)]
mod tests;
