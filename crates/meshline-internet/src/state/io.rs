// SPDX-License-Identifier: GPL-3.0-or-later
//! 拨号与本地地址：驱动循环的输入口，以及供测试/运维观察的计数。

use libp2p::{Multiaddr, PeerId};

use super::{Command, Shared};
use std::sync::atomic::Ordering;

use super::push_unique;

impl Shared {
    /// 下发一次拨号。返回 `false` 表示驱动循环已经不在。
    pub(crate) fn dial(&self, addr: Multiaddr) -> bool {
        self.dials.fetch_add(1, Ordering::SeqCst);
        self.commands.send(Command::Dial(addr)).is_ok()
    }

    pub(crate) fn dials(&self) -> u64 {
        self.dials.load(Ordering::SeqCst)
    }

    pub(crate) fn relay_uses(&self) -> u64 {
        self.relay_uses.load(Ordering::SeqCst)
    }

    pub(crate) fn record_listen(&self, addr: Multiaddr) {
        if push_unique(&mut self.listens.lock().expect("state lock"), addr) {
            self.bump();
        }
    }

    pub(crate) fn record_external(&self, addr: Multiaddr) {
        if push_unique(&mut self.externals.lock().expect("state lock"), addr) {
            self.bump();
        }
    }

    pub(crate) fn listens(&self) -> Vec<Multiaddr> {
        self.listens.lock().expect("state lock").clone()
    }

    pub(crate) fn externals(&self) -> Vec<Multiaddr> {
        self.externals.lock().expect("state lock").clone()
    }

    pub(crate) fn addresses_of(&self, peer: PeerId) -> Vec<Multiaddr> {
        self.addrs
            .lock()
            .expect("state lock")
            .get(&peer)
            .cloned()
            .unwrap_or_default()
    }

    pub(crate) fn connected(&self) -> Vec<PeerId> {
        self.connected
            .lock()
            .expect("state lock")
            .iter()
            .copied()
            .collect()
    }
}
