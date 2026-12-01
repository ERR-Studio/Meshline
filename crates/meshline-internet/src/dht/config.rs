// SPDX-License-Identifier: GPL-3.0-or-later
//! Kademlia 参数（ADR-0012 决策表第一行）。
//!
//! 默认值就是 ADR 写下的数字：k=20、α=3、查询超时 60 s。移动链路下的 180 s 查询超时由调用方
//! 覆盖，不在本 crate 里按链路类型分支（`C-LINK-3`：链路差异不进上层）。

use std::num::NonZeroUsize;
use std::time::Duration;

/// 桶容量 k。
pub const DEFAULT_BUCKET_SIZE: usize = 20;

/// 并发查询度 α。
pub const DEFAULT_PARALLELISM: usize = 3;

/// 查询超时。
pub const DEFAULT_QUERY_TIMEOUT: Duration = Duration::from_secs(60);

/// 记录复制节奏：在 TTL 的 25% 处重投。最短 TTL 是 30 min，这里取它的 25%。
pub const DEFAULT_REPLICATION_INTERVAL: Duration = Duration::from_secs(450);

/// 单条记录值的默认上限。最大的一类是 `inbox` 队列，8 KiB 足够放 64 个 128 字节指针。
pub const DEFAULT_MAX_VALUE_BYTES: usize = 8 * 1024;

/// 本地记录池容量。ADR-0012 的写入配额由 `meshline-discovery` 按 peer 计，这里只是内存上限。
pub const DEFAULT_MAX_RECORDS: usize = 4096;

/// 节点在 DHT 里扮演什么角色。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum DhtMode {
    /// 由 libp2p 决定：确认了外部地址才转为服务端。
    #[default]
    Auto,
    /// 只查询、不服务其他节点。
    Client,
    /// 接受入站查询，为路由表里的其他节点保存记录。
    Server,
}

/// 一行 DHT 参数。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DhtConfig {
    /// 桶容量 k。
    pub bucket_size: usize,
    /// 并发查询度 α。
    pub parallelism: usize,
    /// 单次查询超时。
    pub query_timeout: Duration,
    /// 记录重投间隔。
    pub replication_interval: Duration,
    /// 本地记录池容量。
    pub max_records: usize,
    /// 单条记录值上限。
    pub max_value_bytes: usize,
    /// 角色。
    pub mode: DhtMode,
}

impl Default for DhtConfig {
    fn default() -> Self {
        Self {
            bucket_size: DEFAULT_BUCKET_SIZE,
            parallelism: DEFAULT_PARALLELISM,
            query_timeout: DEFAULT_QUERY_TIMEOUT,
            replication_interval: DEFAULT_REPLICATION_INTERVAL,
            max_records: DEFAULT_MAX_RECORDS,
            max_value_bytes: DEFAULT_MAX_VALUE_BYTES,
            mode: DhtMode::Auto,
        }
    }
}

impl DhtConfig {
    /// 桶容量，至少为 1；k=0 会让路由表无法保存任何对端。
    pub(crate) fn k(&self) -> NonZeroUsize {
        NonZeroUsize::new(self.bucket_size.max(1)).expect("max(1) is never zero")
    }

    /// 并发查询度，至少为 1。
    pub(crate) fn alpha(&self) -> NonZeroUsize {
        NonZeroUsize::new(self.parallelism.max(1)).expect("max(1) is never zero")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_adr_table() {
        let config = DhtConfig::default();
        assert_eq!(config.bucket_size, 20, "ADR-0012: k = 20");
        assert_eq!(config.parallelism, 3, "ADR-0012: alpha = 3");
        assert_eq!(config.query_timeout, Duration::from_secs(60));
        assert_eq!(config.mode, DhtMode::Auto);
    }

    #[test]
    fn a_zero_bucket_size_cannot_produce_a_zero_sized_table() {
        let config = DhtConfig {
            bucket_size: 0,
            parallelism: 0,
            ..DhtConfig::default()
        };
        assert_eq!(config.k().get(), 1);
        assert_eq!(config.alpha().get(), 1);
    }
}
