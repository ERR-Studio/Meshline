// SPDX-License-Identifier: GPL-3.0-or-later
//! 发现的阶段顺序（规格「节点发现」实现约束）。
//!
//! 规格要求双轨：bootstrap 列表拿初始 peer，DHT 负责后续发现与路由表维护，两者互为备份，
//! 并且不得把「bootstrap 列表全部在线」写成入网前提。这里用计划类型把这条写进行为里：DHT
//! 阶段永远存在，bootstrap 只可能缺席。

/// 一个发现阶段。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DiscoveryStage {
    /// 启动时连接 bootstrap 列表，换取第一批 peer。
    Bootstrap,
    /// 通过 DHT 持续发现 peer 并维护路由表。
    DistributedHashTable,
}

/// 一次入网要依次执行的发现阶段。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DiscoveryPlan {
    stages: Vec<DiscoveryStage>,
}

impl DiscoveryPlan {
    /// 生成入网计划。
    ///
    /// `bootstrap_available` 为假时计划里只剩 DHT，仍然可用——这正是规格要求的行为。
    #[must_use]
    pub fn for_join(bootstrap_available: bool) -> Self {
        let mut stages = Vec::with_capacity(2);
        if bootstrap_available {
            stages.push(DiscoveryStage::Bootstrap);
        }
        stages.push(DiscoveryStage::DistributedHashTable);
        Self { stages }
    }

    /// 依次执行的阶段。
    #[must_use]
    pub fn stages(&self) -> &[DiscoveryStage] {
        &self.stages
    }

    /// 计划是否包含 DHT 阶段。永远为真，保留为可断言的不变量。
    #[must_use]
    pub fn uses_dht(&self) -> bool {
        self.stages.contains(&DiscoveryStage::DistributedHashTable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bootstrap_comes_first_when_it_is_reachable() {
        let plan = DiscoveryPlan::for_join(true);
        assert_eq!(
            plan.stages(),
            &[
                DiscoveryStage::Bootstrap,
                DiscoveryStage::DistributedHashTable
            ]
        );
    }

    #[test]
    fn losing_every_bootstrap_peer_still_joins_the_network() {
        let plan = DiscoveryPlan::for_join(false);
        assert_eq!(plan.stages(), &[DiscoveryStage::DistributedHashTable]);
        assert!(plan.uses_dht());
    }

    #[test]
    fn the_dht_stage_is_never_dropped() {
        assert!(DiscoveryPlan::for_join(true).uses_dht());
        assert!(DiscoveryPlan::for_join(false).uses_dht());
    }
}
