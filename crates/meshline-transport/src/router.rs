// SPDX-License-Identifier: GPL-3.0-or-later
//! 多通道路由（任务：按对端选路、同时保活多条、链路死亡时迁移在途会话）。
//!
//! 路由只认 [`Channel`]：它不知道任何链路实现的存在，也不要求互联网通道存在——本地链路只有
//! 蓝牙时，路由照样完整工作（规格「传输层」、`C-LINK-3`）。
//!
//! 选路顺序由 [`RoutePolicy`] 显式给出。规格 `C-LINK-4` 把链路切换策略留给 ADR，所以这里不设
//! 内置顺序：调用方（装配层）提供顺序，路由只执行，不替它决定。

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use meshline_core::NodeId;
use tokio::sync::Mutex;

use crate::address::PeerAddr;
use crate::capability::Capability;
use crate::channel::{Channel, ChannelKind};
use crate::error::ChannelError;

mod delivery;
mod policy;
mod send;

pub use delivery::{Delivery, Migration};
pub use policy::RoutePolicy;

/// 一个对端的会话状态。
#[derive(Debug, Default)]
struct Session {
    active: Option<ChannelKind>,
    dead: HashSet<ChannelKind>,
}

/// 多通道路由。
pub struct Router {
    channels: Vec<Arc<dyn Channel>>,
    policy: RoutePolicy,
    sessions: Mutex<HashMap<NodeId, Session>>,
}

impl Router {
    /// 按通道集合与优先级装配路由。顺序里没有的通道不会被选中。
    #[must_use]
    pub fn new(channels: Vec<Arc<dyn Channel>>, policy: RoutePolicy) -> Self {
        Self {
            channels,
            policy,
            sessions: Mutex::new(HashMap::new()),
        }
    }

    /// 各通道的能力描述，按装配顺序。
    #[must_use]
    pub fn capabilities(&self) -> Vec<Capability> {
        self.channels
            .iter()
            .map(|channel| channel.capability())
            .collect()
    }

    /// 把对端地址登记到指定通道上。
    ///
    /// # Errors
    ///
    /// 该通道不存在，或它不接受这种地址格式时返回错误。
    pub async fn register(&self, kind: ChannelKind, addr: &PeerAddr) -> Result<(), ChannelError> {
        let channel = self.channel(kind).ok_or(ChannelError::Unavailable {
            kind,
            pending: "channel is not assembled into this router",
        })?;
        channel.register(addr).await
    }

    /// 该对端当前仍可用的通道，按优先级排序。
    ///
    /// 只有通道级失败才会把通道标成死亡；报文本身太大不会是通道问题。
    pub async fn live_channels(&self, peer: &NodeId) -> Vec<ChannelKind> {
        let sessions = self.sessions.lock().await;
        self.policy
            .order()
            .iter()
            .copied()
            .filter(|kind| self.channel(*kind).is_some())
            .filter(|kind| {
                sessions
                    .get(peer)
                    .is_none_or(|session| !session.dead.contains(kind))
            })
            .collect()
    }

    /// 清除某个对端的死亡标记，让路由重新尝试所有通道。
    pub async fn revive(&self, peer: &NodeId) {
        let mut sessions = self.sessions.lock().await;
        if let Some(session) = sessions.get_mut(peer) {
            session.dead.clear();
            session.active = None;
        }
    }

    fn channel(&self, kind: ChannelKind) -> Option<&Arc<dyn Channel>> {
        self.channels
            .iter()
            .find(|channel| channel.kind() == kind && self.policy.rank(kind).is_some())
    }

    fn next_candidate(&self, session: &Session) -> Option<ChannelKind> {
        let live =
            |kind: &ChannelKind| !session.dead.contains(kind) && self.channel(*kind).is_some();
        if let Some(active) = session.active.filter(live) {
            return Some(active);
        }
        self.policy.order().iter().copied().find(live)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_deduplicates_and_keeps_the_first_position() {
        let policy = RoutePolicy::new([
            ChannelKind::WifiDirect,
            ChannelKind::Bluetooth,
            ChannelKind::WifiDirect,
        ]);
        assert_eq!(
            policy.order(),
            &[ChannelKind::WifiDirect, ChannelKind::Bluetooth]
        );
        assert_eq!(policy.rank(ChannelKind::Bluetooth), Some(1));
        assert_eq!(policy.rank(ChannelKind::Lora), None);
    }
}
