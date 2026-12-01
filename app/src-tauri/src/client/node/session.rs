// SPDX-License-Identifier: GPL-3.0-or-later
//! 每个对端的会话状态：握过手没有、上一条消息确认没有、同一对端的发送锁。
//!
//! 这里处理的是一类真实的失败：对端重启之后它的会话在内存里没了，而本端仍然「以为」会话还在。
//! 判据只有两条——本端是否与它对过手，以及**上一次发送是否收到了确认**。没有确认就是重新握手的
//! 理由；有确认就不能重握手，因为接收端每台设备只留一条会话，而帧的到达顺序不受保证。

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use meshline_core::{IdentityId, MessageId};
use tokio::sync::Mutex as AsyncMutex;

/// 一个对端的会话状态。
#[derive(Default)]
pub(super) struct Sessions {
    /// 已经与哪些对端握过手（会话在本端成立）。
    handshaked: Mutex<BTreeSet<IdentityId>>,
    /// 每个对端最近一次发送的时间。
    sent_at: Mutex<BTreeMap<IdentityId, Instant>>,
    /// 每个对端最近一次「已投递」确认的时间。
    confirmed_at: Mutex<BTreeMap<IdentityId, Instant>>,
    /// 每个对端一把发送锁：同一对端的握手与发送不并发。
    locks: Mutex<BTreeMap<IdentityId, Arc<AsyncMutex<()>>>>,
    /// 先于本端记录到达的确认。确认可能比 `send_direct` 的返回值早，那时还不知道它属于哪条会话。
    early: Mutex<BTreeSet<MessageId>>,
}

impl Sessions {
    /// 同一对端的发送排队走：一次握手 + 一次发送，不会两条同时在路上。
    pub(super) fn lock_for(&self, peer: IdentityId) -> Arc<AsyncMutex<()>> {
        let mut locks = match self.locks.lock() {
            Ok(locks) => locks,
            Err(poisoned) => poisoned.into_inner(),
        };
        Arc::clone(locks.entry(peer).or_default())
    }

    /// 记下「这个对端的会话在本端成立」。
    pub(super) fn mark_handshaked(&self, peer: IdentityId) {
        if let Ok(mut peers) = self.handshaked.lock() {
            peers.insert(peer);
        }
    }

    /// 记下一条消息刚发出去。
    pub(super) fn note_sent(&self, peer: IdentityId) {
        if let Ok(mut sent) = self.sent_at.lock() {
            sent.insert(peer, Instant::now());
        }
    }

    /// 记下这个对端确认收到了一条消息（「已投递」推进）。
    pub(super) fn note_confirmed(&self, peer: IdentityId) {
        if let Ok(mut confirmed) = self.confirmed_at.lock() {
            confirmed.insert(peer, Instant::now());
        }
    }

    /// 一条确认到了，但本端还不知道它属于哪条会话（消息记录还没写进去）。
    pub(super) fn remember_confirmation(&self, id: MessageId) {
        if let Ok(mut ids) = self.early.lock() {
            ids.insert(id);
        }
    }

    /// 这条消息的确认是不是先到过。取走之后不再重复计数。
    pub(super) fn take_confirmation(&self, id: &MessageId) -> bool {
        self.early
            .lock()
            .map(|mut ids| ids.remove(id))
            .unwrap_or(false)
    }

    /// 是否还需要握手：本端还没与它对过手，或者上一次发送一直没有被确认。
    pub(super) fn needs_handshake(&self, peer: IdentityId) -> bool {
        let handshaked = self
            .handshaked
            .lock()
            .map(|peers| peers.contains(&peer))
            .unwrap_or(false);
        !handshaked || self.outstanding_send(peer)
    }

    /// 在确认到来之前等一下：同一会话下连续发送不该因为「还没确认」就重新握手。
    ///
    /// 等不到就说明那条消息大概到不了对端（对端重启过），这时重新握手是唯一能恢复的路。
    pub(super) async fn wait_confirmed(&self, peer: IdentityId, budget: Duration) {
        let deadline = Instant::now() + budget;
        while self.outstanding_send(peer) {
            if Instant::now() >= deadline {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    fn outstanding_send(&self, peer: IdentityId) -> bool {
        let sent = self
            .sent_at
            .lock()
            .ok()
            .and_then(|sent| sent.get(&peer).copied());
        let confirmed = self
            .confirmed_at
            .lock()
            .ok()
            .and_then(|confirmed| confirmed.get(&peer).copied());
        match (sent, confirmed) {
            (Some(sent), Some(confirmed)) => confirmed < sent,
            (Some(_), None) => true,
            (None, _) => false,
        }
    }
}
