// SPDX-License-Identifier: GPL-3.0-or-later
//! 集成测试共用的装配：一个已经装好对象的存储服务，外加故障注入入口。

use std::sync::Arc;

use meshline_core::{BlobId, NodeId};
use meshline_incentive::{
    ChainClient, ChainReceipt, ContributionEvent, IncentiveError, TombstoneTarget,
};
use meshline_storage::{
    CountingBlobIds, InMemoryShardStore, ReedSolomon, ShardKey, StorageError, StorageService,
};

use super::{XorSealer, nodes, payload, policy};

/// 异或替身的内容密钥掩码。
pub const KEY: u8 = 0xff;

/// 一个装好单个对象的服务。
pub struct Harness {
    /// 被测服务。
    pub service: StorageService,
    /// 分片仓库句柄，用来注入故障。
    pub store: Arc<InMemoryShardStore>,
    /// 已存放对象的标识。
    pub blob: BlobId,
    /// 原始明文。
    pub plaintext: Vec<u8>,
}

impl Harness {
    /// 存一份 `len` 字节的内容，参数为 k+m。
    pub async fn store_object(data_shards: u16, parity_shards: u16, len: usize) -> Self {
        let store = Arc::new(InMemoryShardStore::new());
        let service = StorageService::new(
            Arc::new(ReedSolomon::new()),
            store.clone(),
            Arc::new(CountingBlobIds::new()),
            nodes(10),
            13,
        );
        let plaintext = payload(len);
        let manifest = service
            .store_plaintext(
                &XorSealer(KEY),
                &plaintext,
                policy(data_shards, parity_shards),
            )
            .await
            .expect("store");
        Self {
            service,
            store,
            blob: manifest.blob,
            plaintext,
        }
    }

    /// 清单里每个分片的落点。
    pub fn slots(&self) -> Vec<(NodeId, ShardKey)> {
        let manifest = self
            .service
            .manifest(&self.blob)
            .expect("manifest")
            .expect("visible");
        let mut slots = Vec::new();
        for layout in &manifest.stripes {
            for slot in &layout.slots {
                slots.push((slot.node, manifest.key(layout.index, slot.index)));
            }
        }
        slots
    }

    /// 让前 `count` 个分片从各自的节点上消失。
    pub fn lose(&self, count: usize) {
        for (node, key) in self.slots().into_iter().take(count) {
            assert!(self.store.lose(&node, &key).expect("lose"));
        }
    }

    /// 通过服务取回明文。
    pub async fn read(&self) -> Result<Option<Vec<u8>>, StorageError> {
        self.service
            .retrieve_plaintext(&XorSealer(KEY), &self.blob)
            .await
    }

    /// 仓库里现存的分片数量。
    pub fn shard_count(&self) -> usize {
        self.store.len().expect("shard count")
    }
}

/// 记账用的链客户端替身。
pub struct RecordingChain {
    /// 是否拒绝墓碑标记。
    pub refuses: bool,
}

impl ChainClient for RecordingChain {
    fn submit_contribution(
        &self,
        _event: &ContributionEvent,
    ) -> Result<ChainReceipt, IncentiveError> {
        Ok(ChainReceipt { height: 1 })
    }

    fn record_tombstone(&self, target: TombstoneTarget) -> Result<ChainReceipt, IncentiveError> {
        match target {
            TombstoneTarget::Blob(_) if !self.refuses => Ok(ChainReceipt { height: 42 }),
            _ => Err(IncentiveError::Rejected {
                reason: "test chain refuses tombstones",
            }),
        }
    }
}
