// SPDX-License-Identifier: GPL-3.0-or-later
//! 确定性的本地链路模拟器——**测试传输，不是网络实现**。
//!
//! 只在 CI 与测试里使用：若干节点挂在同一段虚拟介质上，按链路特性档（[`crate::profile`]）
//! 执行单帧上限、按标称丢包率确定性丢帧，并按虚拟时钟记录到达时刻。它不打开任何套接字、
//! 不调用任何 OS API，也不出现在 `meshline-node` 的装配里。
//!
//! 为什么需要它：规格要求「互联网不可用时，已具备本地链路的设备之间仍应能完成通信」。真实
//! 蓝牙 / Wi-Fi Direct / LoRa 的 OS 绑定尚未接入（见 [`crate::adapters`]），但上面这条行为必须
//! 现在就能在 CI 里被验证，而且必须可重复——所以丢包用固定种子，时延用虚拟时钟，测试里没有
//! 任何 sleep。

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};

use meshline_core::NodeId;
use meshline_transport::Inbound;
use tokio::sync::{Mutex, mpsc};

use crate::profile::LinkProfile;

mod link;

pub use link::SimLink;

/// 一条已投递的帧，附上它在虚拟时钟上应当到达的时刻。
pub(crate) struct Delivered {
    pub(crate) inbound: Inbound,
    pub(crate) arrived_at_ms: u64,
}

/// 虚拟介质：所有节点的收发都经过它，因此投递顺序与丢包都可重复。
pub struct SimMedium {
    seed: StdMutex<u64>,
    pub(crate) clock_ms: AtomicU64,
    pub(crate) nodes: StdMutex<HashMap<NodeId, mpsc::UnboundedSender<Delivered>>>,
    pub(crate) sent: AtomicU64,
    pub(crate) dropped: AtomicU64,
}

impl std::fmt::Debug for SimMedium {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SimMedium")
            .field("sent", &self.sent.load(Ordering::SeqCst))
            .field("dropped", &self.dropped.load(Ordering::SeqCst))
            .finish()
    }
}

impl SimMedium {
    /// 建立一段虚拟介质。同一 `seed` 与同一发送顺序必然得到同一结果。
    #[must_use]
    pub fn new(seed: u64) -> Arc<Self> {
        Arc::new(Self {
            seed: StdMutex::new(seed),
            clock_ms: AtomicU64::new(0),
            nodes: StdMutex::new(HashMap::new()),
            sent: AtomicU64::new(0),
            dropped: AtomicU64::new(0),
        })
    }

    /// 把一个节点接入介质，得到它在同一段介质上的链路视图。
    ///
    /// # Panics
    ///
    /// 同一节点重复接入时 panic：测试里这是装配错误，不是运行时状况。
    pub fn attach(self: &Arc<Self>, node: NodeId, profile: LinkProfile) -> SimLink {
        let (sender, receiver) = mpsc::unbounded_channel();
        let previous = self.nodes.lock().expect("medium lock").insert(node, sender);
        assert!(previous.is_none(), "node already attached to this medium");
        SimLink::new(node, profile, Arc::clone(self), Mutex::new(receiver))
    }

    /// 介质上累计发出的帧数。
    #[must_use]
    pub fn sent(&self) -> u64 {
        self.sent.load(Ordering::SeqCst)
    }

    /// 介质上按丢包率丢掉的帧数。
    #[must_use]
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::SeqCst)
    }

    pub(crate) fn next_random(&self) -> u64 {
        let mut seed = self.seed.lock().expect("medium lock");
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        *seed
    }
}
