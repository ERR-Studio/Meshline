// SPDX-License-Identifier: GPL-3.0-or-later
//! 一次入网的阶段顺序与结果。
//!
//! 每个阶段都只是「试着连上」：连不上就交给下一阶段，任何阶段失败都不阻止节点启动。

use std::time::Duration;

use meshline_internet::RoutingView;

use crate::DiscoveryError;
use crate::node::{Discovery, POLL_INTERVAL, SNAPSHOT_BUDGET};

/// 一次入网的结果。每一条发现路径各自报告它拿到了什么。
///
/// 计数用的是**已建立连接**的对端，不是路由表条目数：一条死地址也可能躺在路由表里，把条目数
/// 当成功信号会把「列表全挂」看成「已经入网」。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct JoinReport {
    /// 签名列表里还活着的条目数。
    pub bootstrap_entries: usize,
    /// bootstrap 阶段结束时的连接数。
    pub bootstrap_peers: usize,
    /// 种子阶段结束时的连接数（bootstrap 阶段已成功时与上面相同）。
    pub seed_peers: usize,
    /// 最终的路由表快照。
    pub routing: RoutingView,
}

impl JoinReport {
    /// 这次入网是否拿到了至少一个对端。
    #[must_use]
    pub fn joined(&self) -> bool {
        self.seed_peers > 0
    }

    /// 走的是不是种子退路（bootstrap 阶段一个对端都没连上，靠记住的对端入网）。
    #[must_use]
    pub fn used_seed_fallback(&self) -> bool {
        self.bootstrap_peers == 0
    }
}

impl Discovery {
    /// 入网。
    ///
    /// # Errors
    ///
    /// 通道已关闭等底层失败时返回错误。一个对端都没拿到**不是**错误：那只是说明这台机器现在
    /// 谁也够不着，[`JoinReport::joined`] 为假。
    pub async fn join(&mut self, now: u64, budget: Duration) -> Result<JoinReport, DiscoveryError> {
        let live = self.chain.entries(now);
        let bootstrap_entries = live.len();
        let bootstrap_peers = self.boot_entries(&live, budget).await;

        let seed_peers = if bootstrap_peers > 0 {
            bootstrap_peers
        } else {
            self.boot_addresses(&self.seeds.addresses(), budget).await
        };

        self.absorb(now).await?;
        let routing = self.dht.view(SNAPSHOT_BUDGET).await?;
        Ok(JoinReport {
            bootstrap_entries,
            bootstrap_peers,
            seed_peers,
            routing,
        })
    }

    /// 拨 bootstrap 条目：**每条条目只拨它自己身份对应的地址**。
    ///
    /// 版本链比对的是条目身份，不比对地址里的 `/p2p/`。如果这里不把两者对上，一条签名合法的
    /// 条目就能把地址指向别人的节点；因此 [`DhtHandle::dial_for`] 只接受最后一个 `/p2p/` 与条目
    /// 身份一致的地址，其余直接跳过。
    async fn boot_entries(
        &self,
        entries: &[&crate::bootstrap::BootstrapEntry],
        budget: Duration,
    ) -> usize {
        let dialled: usize = entries
            .iter()
            .map(|entry| self.dht.dial_for(entry.peer_id(), entry.addresses()))
            .sum();
        self.after_dial(dialled, budget).await
    }

    /// 拨一批「已经认识的对端」地址（名册里的地址自带身份，没有单独的条目可比对）。
    async fn boot_addresses(&self, addresses: &[String], budget: Duration) -> usize {
        let dialled = self.dht.dial(addresses);
        self.after_dial(dialled, budget).await
    }

    /// 拨号已经发出之后：等连接，连上了再让 Kademlia 拿它做一次 bootstrap 查询。
    ///
    /// 顺序是有意的：拨号失败只是失败，不会变成一条「已知对端」躺在路由表里；路由表只装真的
    /// 连通过的对端（它们的地址来自 identify）。
    async fn after_dial(&self, dialled: usize, budget: Duration) -> usize {
        if dialled == 0 {
            return 0;
        }
        let connected = self.wait_for_peer(budget).await;
        if connected > 0 {
            // 路由表里已经有对端，这次查询才会真正走到它们身上。
            let _ = self.dht.bootstrap(budget).await;
        }
        connected
    }

    /// 等第一个对端真正连上，直到预算用完。
    async fn wait_for_peer(&self, budget: Duration) -> usize {
        let deadline = tokio::time::Instant::now() + budget;
        loop {
            let peers = self.connected();
            if peers > 0 || tokio::time::Instant::now() >= deadline {
                return peers;
            }
            tokio::time::sleep(POLL_INTERVAL).await;
        }
    }

    /// 当前连上的对端数。
    #[must_use]
    pub fn connected(&self) -> usize {
        self.dht.connected_peers().len()
    }

    /// 把路由表里认识的对端记进名册：下次 bootstrap 全挂时，它们就是入网入口。
    ///
    /// # Errors
    ///
    /// 驱动循环已结束时返回错误。
    pub async fn absorb(&mut self, now: u64) -> Result<(), DiscoveryError> {
        for (node, addresses) in self.dht.known_peers(SNAPSHOT_BUDGET).await? {
            self.seeds.remember(node, addresses, now);
        }
        Ok(())
    }
}
