// SPDX-License-Identifier: GPL-3.0-or-later
//! 单个对端能往本端推多少分片。
//!
//! 没有这一条，任何一个联系人——包括一台已经被攻陷的设备——都能把本端磁盘写满，只需要不停
//! 发存分片请求。上界按**对端**记：按整个节点记账的话，一个对端就能把别人该有的份额吃掉。
//!
//! 记账的基准是**仓库里的事实**：每次准入之前，账本先按 [`ShardStore::held`] 把某个对端的占
//! 用对齐到盘上实际持有的量，再记下这一片。重启之后账本是空的，第一次写入就从盘上读回真实数
//! 字——配额因此活得过重启，而一个半途而废的写入（临时文件）从来不在这个数字里。

use std::collections::BTreeMap;
use std::sync::Mutex;

use meshline_core::NodeId;

use crate::store::{Held, ShardKey};

/// 一个对端的配额。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct QuotaConfig {
    /// 这个对端最多能在本端占多少字节。
    pub max_bytes_per_peer: u64,
    /// 这个对端最多能在本端放多少片。
    pub max_shards_per_peer: u32,
}

impl QuotaConfig {
    /// 默认上界：每对端 1 GiB 或 65536 片。
    ///
    /// 两个数都是「一个设备不至于被一个对端挤爆」的量级，而不是经济参数：真实容量来自
    /// `[storage] capacity_gib`，装配层按它换算后传进来。
    pub const DEFAULT: Self = Self {
        max_bytes_per_peer: 1 << 30,
        max_shards_per_peer: 1 << 16,
    };
}

impl Default for QuotaConfig {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[derive(Default)]
struct PeerHeld {
    bytes: u64,
    shards: u32,
    keys: BTreeMap<ShardKey, u64>,
}

/// 按对端记账的配额。
pub(crate) struct QuotaLedger {
    config: QuotaConfig,
    held: Mutex<BTreeMap<NodeId, PeerHeld>>,
}

/// 一次准入失败：现在占了多少、上限是多少。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct OverQuota {
    pub(crate) used: u64,
    pub(crate) limit: u64,
}

impl QuotaLedger {
    pub(crate) fn new(config: QuotaConfig) -> Self {
        Self {
            config,
            held: Mutex::new(BTreeMap::new()),
        }
    }

    /// 把一个对端的账目对齐到仓库里的事实。
    ///
    /// 已经在仓库里的键不会再走准入（那一片已经被读到了，存分片的路径直接回「收下了」），所以
    /// 对齐之后清空键表不会让同一片被算两次。
    pub(crate) fn reconcile(&self, peer: &NodeId, held: Option<Held>) {
        let Some(held) = held else {
            return;
        };
        let Ok(mut ledger) = self.held.lock() else {
            return;
        };
        let entry = ledger.entry(*peer).or_default();
        entry.bytes = held.bytes;
        entry.shards = held.shards;
        entry.keys.clear();
    }

    /// 记下一片。超界时什么都不记，并把现状报给调用方。
    pub(crate) fn admit(
        &self,
        peer: &NodeId,
        key: &ShardKey,
        bytes: usize,
    ) -> Result<(), OverQuota> {
        let Ok(mut held) = self.held.lock() else {
            return Err(OverQuota { used: 0, limit: 0 });
        };
        let entry = held.entry(*peer).or_default();
        let size = u64::try_from(bytes).unwrap_or(u64::MAX);
        let previous = entry.keys.get(key).copied().unwrap_or(0);
        let total = entry.bytes.saturating_sub(previous).saturating_add(size);
        let new_shard = !entry.keys.contains_key(key);
        if total > self.config.max_bytes_per_peer {
            return Err(OverQuota {
                used: entry.bytes,
                limit: self.config.max_bytes_per_peer,
            });
        }
        if new_shard && entry.shards >= self.config.max_shards_per_peer {
            return Err(OverQuota {
                used: entry.bytes,
                limit: self.config.max_bytes_per_peer,
            });
        }
        if new_shard {
            entry.shards = entry.shards.saturating_add(1);
        }
        entry.keys.insert(*key, size);
        entry.bytes = total;
        Ok(())
    }

    /// 某个对端现在占了多少字节。
    pub(crate) fn used(&self, peer: &NodeId) -> u64 {
        self.held
            .lock()
            .ok()
            .and_then(|held| held.get(peer).map(|entry| entry.bytes))
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests;
