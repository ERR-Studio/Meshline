//! 入网：bootstrap 先打、DHT 接手，两者互不设前提（规格「节点发现」、`C-DISC-2`、`C-DISC-3`）。
//!
//! 双轨在这里合流，但**谁先谁后不是入网条件**：
//!
//! 1. bootstrap 阶段：把签名列表里的地址直接拨过去；
//! 2. 种子阶段：bootstrap 一个对端都没拿到时，用本地名册里记住的对端再试一次；
//! 3. 之后：路由表自己维护（kad 的周期性刷新），本端持续把新学到的对端记进名册。
//!
//! 三个阶段都没有「全部在线」这种前提。整个 bootstrap 列表都不可达、而名册里还有一个认识的
//! 对端时，节点照样入网——这是验收测试，不是边角情况。

mod join;

pub use join::JoinReport;

use std::time::Duration;

use meshline_core::NodeId;
use meshline_internet::{DhtHandle, InternetChannel, InternetConfig};

use crate::DiscoveryError;
use crate::bootstrap::Chain;
use crate::privacy::LookupPolicy;
use crate::quota::Quota;
use crate::routing::SeedRoster;

/// 等待路由表变化时的轮询间隔。等待本身有显式预算，这个值只是检查频率。
pub(crate) const POLL_INTERVAL: Duration = Duration::from_millis(25);

/// 读路由表这类本地查询的预算。
pub(crate) const SNAPSHOT_BUDGET: Duration = Duration::from_secs(5);

/// 一个参与发现的节点：一条互联网通道、一个 DHT 句柄、一条 bootstrap 版本链。
pub struct Discovery {
    channel: InternetChannel,
    dht: DhtHandle,
    chain: Chain,
    seeds: SeedRoster,
    quota: Quota,
    policy: LookupPolicy,
}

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
        let channel = InternetChannel::start(config).await?;
        let dht = channel.dht().ok_or(DiscoveryError::Malformed {
            reason: "the channel did not expose a DHT handle",
        })?;
        Ok(Self {
            channel,
            dht,
            chain,
            seeds: SeedRoster::new(),
            quota: Quota::new(),
            policy,
        })
    }

    /// 本端标识。
    #[must_use]
    pub fn local(&self) -> NodeId {
        self.dht.local_node()
    }

    /// 本端监听地址串，供测试与装配层拼 `/p2p/` 地址。
    #[must_use]
    pub fn listen_addresses(&self) -> Vec<String> {
        self.channel
            .listen_addresses()
            .into_iter()
            .map(|address| address.to_string())
            .collect()
    }

    /// 本端监听地址串，每条都拼上 `/p2p/<本端 id>`，可以直接交给别的节点拨。
    ///
    /// bootstrap 条目、`peer` 记录里的地址就是这个形状。
    #[must_use]
    pub fn dialable_addresses(&self) -> Vec<String> {
        let Some(peer) = self.channel.peer_id_base58() else {
            return Vec::new();
        };
        self.listen_addresses()
            .into_iter()
            .map(|address| format!("{address}/p2p/{peer}"))
            .collect()
    }

    /// 当前的 bootstrap 版本链。
    #[must_use]
    pub fn chain(&self) -> &Chain {
        &self.chain
    }

    /// 本地记住的对端名册。
    #[must_use]
    pub fn seeds(&self) -> &SeedRoster {
        &self.seeds
    }

    /// 直接给一份「已经认识的对端」地址：上一次会话留下的，或本地链路邻居告诉的。
    pub fn remember(&mut self, node: NodeId, addresses: Vec<String>, now: u64) {
        self.seeds.remember(node, addresses, now);
    }

    /// DHT 句柄，供装配层做别的查询。
    #[must_use]
    pub fn dht(&self) -> &DhtHandle {
        &self.dht
    }

    pub(crate) fn policy(&self) -> LookupPolicy {
        self.policy
    }

    pub(crate) fn quota_mut(&mut self) -> &mut Quota {
        &mut self.quota
    }
}
