// SPDX-License-Identifier: GPL-3.0-or-later
//! 介质上的一个节点视图：发送时按特性档丢帧、按虚拟时钟记到达时刻。

use std::sync::Arc;
use std::sync::atomic::Ordering;

use async_trait::async_trait;
use meshline_core::NodeId;
use meshline_transport::{Capability, Channel, ChannelError, ChannelKind, Inbound, Receipt};
use tokio::sync::{Mutex, mpsc};

use super::{Delivered, SimMedium};
use crate::profile::LinkProfile;

/// 一个节点在该介质上的链路。
pub struct SimLink {
    local: NodeId,
    profile: LinkProfile,
    medium: Arc<SimMedium>,
    inbox: Mutex<mpsc::UnboundedReceiver<Delivered>>,
}

impl std::fmt::Debug for SimLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SimLink")
            .field("local", &self.local)
            .field("kind", &self.profile.kind)
            .finish()
    }
}

impl SimLink {
    pub(super) fn new(
        local: NodeId,
        profile: LinkProfile,
        medium: Arc<SimMedium>,
        inbox: Mutex<mpsc::UnboundedReceiver<Delivered>>,
    ) -> Self {
        Self {
            local,
            profile,
            medium,
            inbox,
        }
    }

    /// 本节点在介质上的标识。
    #[must_use]
    pub fn local(&self) -> NodeId {
        self.local
    }

    /// 取下一条入站帧，并给出它在虚拟时钟上的到达时刻。
    ///
    /// # Errors
    ///
    /// 介质上的投递端已关闭时返回 [`ChannelError::Closed`]。
    pub async fn recv_stamped(&self) -> Result<(Inbound, u64), ChannelError> {
        let mut inbox = self.inbox.lock().await;
        let delivered = inbox.recv().await.ok_or(ChannelError::Closed {
            kind: self.profile.kind,
        })?;
        Ok((delivered.inbound, delivered.arrived_at_ms))
    }

    /// 取走已经投递到本节点的下一帧；队列为空时立刻返回 `None`。
    ///
    /// 模拟器不睡眠，所以测试可以用它观察「这一帧被丢了没有」，而不必等一个永远不会到的帧。
    pub async fn try_recv_stamped(&self) -> Option<(Inbound, u64)> {
        let mut inbox = self.inbox.lock().await;
        inbox
            .try_recv()
            .ok()
            .map(|delivered| (delivered.inbound, delivered.arrived_at_ms))
    }
}

#[async_trait]
impl Channel for SimLink {
    fn kind(&self) -> ChannelKind {
        self.profile.kind
    }

    fn capability(&self) -> Capability {
        self.profile.capability()
    }

    async fn send(&self, peer: &NodeId, payload: &[u8]) -> Result<Receipt, ChannelError> {
        if payload.len() > self.profile.mtu {
            return Err(ChannelError::TooLarge {
                limit: self.profile.mtu,
                size: payload.len(),
                kind: self.profile.kind,
            });
        }
        let sender = self
            .medium
            .nodes
            .lock()
            .expect("medium lock")
            .get(peer)
            .cloned()
            .ok_or(ChannelError::PeerUnreachable { peer: *peer })?;

        self.medium.sent.fetch_add(1, Ordering::SeqCst);
        let loss_permille = self.profile.loss_permille;
        if loss_permille > 0 && self.medium.next_random() % 1000 < u64::from(loss_permille) {
            self.medium.dropped.fetch_add(1, Ordering::SeqCst);
            return Ok(Receipt {
                bytes: payload.len(),
            });
        }

        let hop_ms = u64::from(self.profile.rtt_millis / 2).max(1);
        let now = self.medium.clock_ms.load(Ordering::SeqCst);
        let arrived_at_ms = now + hop_ms;
        self.medium.clock_ms.store(arrived_at_ms, Ordering::SeqCst);
        let inbound = Inbound {
            from: self.local,
            payload: payload.to_vec(),
        };
        sender
            .send(Delivered {
                inbound,
                arrived_at_ms,
            })
            .map_err(|_| ChannelError::PeerUnreachable { peer: *peer })?;
        Ok(Receipt {
            bytes: payload.len(),
        })
    }

    async fn recv(&self) -> Result<Inbound, ChannelError> {
        self.recv_stamped().await.map(|(inbound, _)| inbound)
    }
}
