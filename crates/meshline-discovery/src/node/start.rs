// SPDX-License-Identifier: GPL-3.0-or-later
//! 把发现挂到一条互联网通道上：节点持有传输，发现只共享同一个句柄。
//!
//! 一个进程里只能有一个 libp2p 身份（`C-DISC-1`、ADR-0012 的种子约定）。因此装配层已经起好通道时，
//! 必须把**同一条通道**交给发现，而不是让发现自己再起一条。[`Discovery::attach`] 收的就是这个句柄；
//! [`Discovery::start`] 与 [`Discovery::start_from_seed`] 只是给测试和独立跑的场景留的便利路径。

use std::sync::{Arc, Mutex};

use meshline_internet::{InternetChannel, InternetConfig};

use crate::DiscoveryError;
use crate::admission::RecordAdmission;
use crate::bootstrap::Chain;
use crate::node::Discovery;
use crate::privacy::LookupPolicy;
use crate::quota::Quota;
use crate::routing::SeedRoster;

impl Discovery {
    /// 起一条通道并挂上 DHT。
    ///
    /// # Errors
    ///
    /// 通道启动失败时返回错误。
    pub async fn start(
        config: InternetConfig,
        chain: Chain,
        policy: LookupPolicy,
    ) -> Result<Self, DiscoveryError> {
        Self::attach(
            Arc::new(InternetChannel::start(config).await?),
            chain,
            policy,
        )
    }

    /// 用固定的 32 字节种子起一条通道：同一个种子就是同一个节点标识。
    ///
    /// 装配层应当把同一份种子同时交给 [`crate::Key::from_seed`] 与这里，于是本端 `peer`/`relay`/
    /// `storage` 记录的键正好由本端 libp2p 公钥算出。
    ///
    /// # Errors
    ///
    /// 通道启动失败时返回错误。
    pub async fn start_from_seed(
        seed: &[u8; 32],
        config: InternetConfig,
        chain: Chain,
        policy: LookupPolicy,
    ) -> Result<Self, DiscoveryError> {
        Self::attach(
            Arc::new(InternetChannel::start_from_seed(seed, config).await?),
            chain,
            policy,
        )
    }

    /// 挂到**节点已有的**通道上。
    ///
    /// 单二进制产品里传输只归节点所有：它起通道、用它收发消息，然后把同一个句柄交给发现。这样
    /// 发现与消息层共用一条 swarm、一个 libp2p 身份、一张路由表，`dialable_addresses` 报出来的
    /// 地址也确实是节点在听的那些。
    ///
    /// `attach` 不碰通道的生命周期语义：拿到的是同一个句柄的克隆，调用方丢掉自己那份也不影响
    /// 已挂上的发现；但反过来说，**发现不会替节点收发消息**——`recv` 仍在节点手里。
    ///
    /// # Errors
    ///
    /// 通道没有启用 DHT（`InternetConfig::with_dht`）时返回 [`DiscoveryError::Malformed`]。
    pub fn attach(
        channel: Arc<InternetChannel>,
        chain: Chain,
        policy: LookupPolicy,
    ) -> Result<Self, DiscoveryError> {
        let dht = channel.dht().ok_or(DiscoveryError::Malformed {
            reason: "the channel did not expose a DHT handle",
        })?;
        // 入站记录与自己的发布共用同一本配额账，并先过一遍验签：别人投来的记录只有合格且没超额
        // 的才会占本地记录池的容量。
        let quota = Arc::new(Mutex::new(Quota::new()));
        dht.set_admission(Arc::new(RecordAdmission::new(Arc::clone(&quota))));
        Ok(Self {
            channel,
            dht,
            chain,
            seeds: SeedRoster::new(),
            quota,
            policy,
        })
    }
}
