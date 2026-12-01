// SPDX-License-Identifier: GPL-3.0-or-later
//! 通道对外的只读视图：计划、路径、中继使用次数、以及等待监听/预留的辅助方法。

use std::time::Duration;

use libp2p::Multiaddr;
use meshline_core::NodeId;
use meshline_transport::{ChannelError, ChannelKind};

use super::InternetChannel;
use crate::dht::DhtHandle;
use crate::identity::peer_id_of;
use crate::plan::{DialPlan, Path};
use crate::wait;

impl InternetChannel {
    /// 当前连接计划的形状（直连一定排第一）。
    #[must_use]
    pub fn plan(&self) -> &DialPlan {
        &self.plan
    }

    /// 本端标识；未启动时为 `None`。
    #[must_use]
    pub fn local_node(&self) -> Option<NodeId> {
        self.inner
            .as_ref()
            .map(|started| started.shared.local_node())
    }

    /// 本端 libp2p 身份的 base58 形式，装配层用它把 `/p2p/<id>` 拼到地址上。
    #[must_use]
    pub fn peer_id_base58(&self) -> Option<String> {
        self.inner
            .as_ref()
            .map(|started| started.shared.local_peer_base58())
    }

    /// DHT 句柄；未启动时为 `None`。
    ///
    /// 发现引擎用它存取记录、登记 bootstrap 地址、读路由表。句柄与帧通道共用同一条 swarm 和
    /// 同一个身份，不需要第二套连接。
    #[must_use]
    pub fn dht(&self) -> Option<DhtHandle> {
        self.inner.as_ref().map(|started| started.dht.clone())
    }

    /// 本端监听地址。
    #[must_use]
    pub fn listen_addresses(&self) -> Vec<Multiaddr> {
        self.inner
            .as_ref()
            .map(|started| started.shared.listens())
            .unwrap_or_default()
    }

    /// 本端被中继接受后的 circuit 地址。
    #[must_use]
    pub fn external_addresses(&self) -> Vec<Multiaddr> {
        self.inner
            .as_ref()
            .map(|started| started.shared.externals())
            .unwrap_or_default()
    }

    /// 与某个对端的连接走的是直连还是中继；未知时为 `None`。
    #[must_use]
    pub fn path_of(&self, node: &NodeId) -> Option<Path> {
        let started = self.inner.as_ref()?;
        let peer = peer_id_of(*node).ok()?;
        started.shared.path_of(peer)
    }

    /// 已经发生过多少次「经中继」的连接。测试用它证明中继没有被偷偷用上。
    #[must_use]
    pub fn relay_uses(&self) -> u64 {
        self.inner
            .as_ref()
            .map(|started| started.shared.relay_uses())
            .unwrap_or(0)
    }

    /// 已经下发过多少次拨号。
    #[must_use]
    pub fn dial_attempts(&self) -> u64 {
        self.inner
            .as_ref()
            .map(|started| started.shared.dials())
            .unwrap_or(0)
    }

    /// ADR-0004 的三个回退触发，按发生顺序。
    #[must_use]
    pub fn fallback_triggers(&self) -> Vec<(NodeId, crate::policy::Trigger)> {
        self.inner
            .as_ref()
            .map(|started| {
                started
                    .shared
                    .triggers()
                    .into_iter()
                    .filter_map(|(peer, trigger)| {
                        crate::identity::node_id_of(peer)
                            .ok()
                            .map(|node| (node, trigger))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// 等到本端有一个监听地址。
    ///
    /// # Errors
    ///
    /// 通道未启动，或预算内没有出现监听地址时返回错误。
    pub async fn wait_listen_address(&self, budget: Duration) -> Result<Multiaddr, ChannelError> {
        let started = self.started()?;
        wait::first_listen(&started.shared, budget)
            .await
            .ok_or(ChannelError::Timeout {
                kind: ChannelKind::Internet,
                after: budget,
            })
    }

    /// 等到中继回执给出 circuit 地址（预留已被接受）。
    ///
    /// # Errors
    ///
    /// 通道未启动，或预算内没有拿到预留时返回错误。
    pub async fn wait_relay_reservation(
        &self,
        budget: Duration,
    ) -> Result<Multiaddr, ChannelError> {
        let started = self.started()?;
        wait::external_circuit(&started.shared, budget)
            .await
            .ok_or(ChannelError::Timeout {
                kind: ChannelKind::Internet,
                after: budget,
            })
    }
}
