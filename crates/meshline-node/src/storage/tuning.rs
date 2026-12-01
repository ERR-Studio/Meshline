// SPDX-License-Identifier: GPL-3.0-or-later
//! 存储面的两个小参数：分布种子与单对端配额。
//!
//! 种子由节点标识派生，所以同一台节点每次算出同一张分布计划；配额按 `[storage] capacity_gib`
//! 换算，没配就用默认上界。两者都不改任何策略——它们只是把配置变成数字。

use meshline_core::NodeId;
use meshline_storage::QuotaConfig;

/// 由节点标识派生分布计划的种子。
#[must_use]
pub fn seed_of(node: NodeId) -> u64 {
    let mut seed = [0_u8; 8];
    seed.copy_from_slice(&node.as_bytes()[..8]);
    u64::from_le_bytes(seed)
}

/// 单对端的配额。
#[must_use]
pub fn quota_for(capacity_gib: u64) -> QuotaConfig {
    if capacity_gib == 0 {
        return QuotaConfig::DEFAULT;
    }
    QuotaConfig {
        max_bytes_per_peer: capacity_gib.saturating_mul(1 << 30),
        ..QuotaConfig::DEFAULT
    }
}
