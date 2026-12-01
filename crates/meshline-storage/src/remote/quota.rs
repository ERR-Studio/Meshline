//! 单个对端能往本端推多少分片。
//!
//! 没有这一条，任何一个联系人——包括一台已经被攻陷的设备——都能把本端磁盘写满，只需要不停
//! 发存分片请求。上界按**对端**记：按整个节点记账的话，一个对端就能把别人该有的份额吃掉。
//! 记账按分片键去重，所以同一片重发不会重复计入（重发是幂等的，配额也该是）。

use std::collections::BTreeMap;
use std::sync::Mutex;

use meshline_core::NodeId;

use crate::store::ShardKey;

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
        let shards = u64::try_from(entry.keys.len()).unwrap_or(u64::MAX);
        let new_shard = previous == 0;
        if total > self.config.max_bytes_per_peer {
            return Err(OverQuota {
                used: entry.bytes,
                limit: self.config.max_bytes_per_peer,
            });
        }
        if new_shard && shards >= u64::from(self.config.max_shards_per_peer) {
            return Err(OverQuota {
                used: entry.bytes,
                limit: self.config.max_bytes_per_peer,
            });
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
mod tests {
    use super::*;
    use meshline_core::BlobId;

    fn peer() -> NodeId {
        NodeId::from_bytes([4; NodeId::LEN])
    }

    fn key(index: u16) -> ShardKey {
        ShardKey::new(BlobId::from_bytes([1; BlobId::LEN]), 0, 0, index)
    }

    #[test]
    fn a_peer_cannot_exceed_its_byte_budget() {
        let ledger = QuotaLedger::new(QuotaConfig {
            max_bytes_per_peer: 100,
            max_shards_per_peer: 10,
        });
        assert!(ledger.admit(&peer(), &key(0), 60).is_ok());
        assert_eq!(
            ledger.admit(&peer(), &key(1), 60),
            Err(OverQuota {
                used: 60,
                limit: 100
            })
        );
        assert_eq!(ledger.used(&peer()), 60, "a refused shard is not counted");
    }

    #[test]
    fn re_storing_the_same_shard_does_not_spend_the_budget_twice() {
        let ledger = QuotaLedger::new(QuotaConfig {
            max_bytes_per_peer: 100,
            max_shards_per_peer: 10,
        });
        for _ in 0..5 {
            assert!(ledger.admit(&peer(), &key(0), 60).is_ok());
        }
        assert_eq!(ledger.used(&peer()), 60);
    }

    #[test]
    fn one_peer_cannot_spend_another_peers_budget() {
        let ledger = QuotaLedger::new(QuotaConfig {
            max_bytes_per_peer: 100,
            max_shards_per_peer: 10,
        });
        assert!(ledger.admit(&peer(), &key(0), 100).is_ok());
        let other = NodeId::from_bytes([5; NodeId::LEN]);
        assert!(ledger.admit(&other, &key(0), 100).is_ok());
    }

    #[test]
    fn the_shard_count_is_bounded_too() {
        let ledger = QuotaLedger::new(QuotaConfig {
            max_bytes_per_peer: u64::MAX,
            max_shards_per_peer: 2,
        });
        assert!(ledger.admit(&peer(), &key(0), 1).is_ok());
        assert!(ledger.admit(&peer(), &key(1), 1).is_ok());
        assert!(ledger.admit(&peer(), &key(2), 1).is_err());
    }
}
