// SPDX-License-Identifier: GPL-3.0-or-later
//! 每个对端的路径与回退策略：路径记录、失败连击、回退触发、探测定时。

use std::time::Duration;

use std::sync::atomic::Ordering;

use libp2p::PeerId;

use super::Shared;
use crate::plan::Path;
use crate::policy::{DialPolicy, PathPolicy, Trigger};

impl Shared {
    /// 记录一条连接走的是直连还是中继。
    pub(crate) fn set_path(&self, peer: PeerId, path: Path) {
        let previous = self.paths.lock().expect("state lock").insert(peer, path);
        if previous == Some(path) {
            return;
        }
        if path == Path::Relay {
            self.relay_uses.fetch_add(1, Ordering::SeqCst);
        }
        self.bump();
    }

    pub(crate) fn path_of(&self, peer: PeerId) -> Option<Path> {
        self.paths.lock().expect("state lock").get(&peer).copied()
    }

    /// 装配层给的时序参数只在该对端第一次出现时生效。
    pub(crate) fn policies_with(&self, peer: PeerId, policy: DialPolicy) -> PathPolicy {
        *self
            .policies
            .lock()
            .expect("state lock")
            .entry(peer)
            .or_insert_with(|| PathPolicy::new(policy))
    }

    /// 直连已经建立：清空失败计数并回到直连。
    pub(crate) fn note_direct(&self, peer: PeerId) {
        self.mutate_policy(peer, |policy, _| {
            policy.on_direct_connection();
            None
        });
    }

    /// 一次 DCUtR 打洞失败；达到 ADR-0004 的门槛时返回触发原因。
    pub(crate) fn note_hole_punch_failure(&self, peer: PeerId) -> Option<Trigger> {
        self.mutate_policy(peer, |policy, now| policy.on_hole_punch_failure(now))
    }

    /// 记录一次回退触发，供测试与运维观察。
    pub(crate) fn record_trigger(&self, peer: PeerId, trigger: Trigger) {
        self.triggers
            .lock()
            .expect("state lock")
            .push((peer, trigger));
    }

    /// 已经发生过的回退触发。
    pub(crate) fn triggers(&self) -> Vec<(PeerId, Trigger)> {
        self.triggers.lock().expect("state lock").clone()
    }

    /// 中继会话到了探测直连的时间；到期后重置计时，避免每次 tick 都拨号。
    pub(crate) fn take_probe_due(&self, peer: PeerId) -> bool {
        let now = self.now();
        let mut policies = self.policies.lock().expect("state lock");
        let policy = policies
            .entry(peer)
            .or_insert_with(|| PathPolicy::new(DialPolicy::default()));
        if !policy.probe_due(now) {
            return false;
        }
        policy.on_direct_probe(now, false);
        true
    }

    fn mutate_policy(
        &self,
        peer: PeerId,
        mutate: impl FnOnce(&mut PathPolicy, Duration) -> Option<Trigger>,
    ) -> Option<Trigger> {
        let now = self.now();
        let mut policies = self.policies.lock().expect("state lock");
        let policy = policies
            .entry(peer)
            .or_insert_with(|| PathPolicy::new(DialPolicy::default()));
        mutate(policy, now)
    }
}
