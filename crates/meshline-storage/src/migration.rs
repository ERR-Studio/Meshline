//! 改参迁移：取代清单，而不是原地改写（ADR-0005）。
//!
//! 冗余参数变了，清单**不会**被修改——清单不可变。流程是：按旧清单取回密文，用新参数重新编码，
//! 生成一份取代旧清单的新清单；旧分片集合进入 [`SUPERSEDE_GRACE_MS`] 宽限期，期内仍可按旧清单
//! 读回，期满之后才可以回收。
//!
//! 整个过程只搬密文：重建用旧分片，重编码用新参数，没有任何一步需要内容密钥，因此明文永远不
//! 会离开密封器边界。

use meshline_core::BlobId;

use crate::{
    ErasurePolicy, StorageError,
    codec::ErasureCoder,
    manifest::{ObjectManifest, ShardSlot},
    placement::{self, NodeCapacity},
    read_path,
    shard::Shard,
    store::ShardStore,
};

/// 旧分片集合被新清单取代之后仍须保留的宽限期：30 天（ADR-0005）。
pub const SUPERSEDE_GRACE_MS: u64 = 30 * 24 * 60 * 60 * 1000;

/// 一次改参迁移。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MigrationPlan {
    /// 对象标识，迁移前后不变。
    pub blob: BlobId,
    /// 旧参数。
    pub from: ErasurePolicy,
    /// 新参数。
    pub to: ErasurePolicy,
    /// 取代旧清单的新清单。
    pub manifest: ObjectManifest,
    /// 新参数下的全部分片，按序号与 `manifest.shards` 对应。
    pub shards: Vec<Shard>,
    /// 迁移完成后不再被新清单引用的旧槽位——由于分片键含世代，这就是旧集合的全部。
    ///
    /// 代价是同一份内容在保留期内存两份；收益是回滚与并读都不需要任何节点配合。
    pub retained: Vec<ShardSlot>,
    /// 取代发生的时刻，毫秒；宽限期从这里起算。
    pub superseded_at_ms: u64,
}

impl MigrationPlan {
    /// 旧集合最早可以被回收的时刻。
    #[must_use]
    pub fn retained_until_ms(&self) -> u64 {
        self.superseded_at_ms.saturating_add(SUPERSEDE_GRACE_MS)
    }

    /// 到了 `now_ms`，旧集合是否已过宽限期、可以回收。
    #[must_use]
    pub fn collection_eligible(&self, now_ms: u64) -> bool {
        now_ms >= self.retained_until_ms()
    }

    /// 写入新参数下的分片。
    ///
    /// 这里不删除任何旧分片：回收要等宽限期结束，而且没有远程擦除入口（规格 C-MSG-4）——旧集合
    /// 只是不再被当前清单引用。
    ///
    /// # Errors
    ///
    /// 任一分片搬运失败时返回错误；已写成的分片保留，重试是幂等的。
    pub fn apply(&self, store: &dyn ShardStore) -> Result<(), StorageError> {
        for shard in &self.shards {
            let node = self
                .manifest
                .slot(shard.index)
                .map(|slot| slot.node)
                .ok_or(StorageError::Internal {
                    reason: "the new manifest is missing a shard slot",
                })?;
            let key = self.manifest.key(shard.index);
            store.put(&node, &key, &shard.bytes)?;
        }
        Ok(())
    }
}

/// 生成一次改参迁移计划。
///
/// # Errors
///
/// 旧分片不足重建门槛、或新参数的编码与分布无法完成时返回错误。
pub fn plan(
    store: &dyn ShardStore,
    coder: &dyn ErasureCoder,
    manifest: &ObjectManifest,
    new_policy: ErasurePolicy,
    nodes: &[NodeCapacity],
    seed: u64,
    now_ms: u64,
) -> Result<MigrationPlan, StorageError> {
    let ciphertext = read_path::recover_ciphertext(store, coder, manifest)?;
    let encoded = coder.encode(&ciphertext, new_policy)?;
    let placements = placement::plan(new_policy, encoded.shard_bytes, nodes, seed)?;
    let next = ObjectManifest::new(
        manifest.blob,
        manifest.next_generation(),
        &encoded,
        &placements,
    )?;

    let retained = manifest
        .shards
        .iter()
        .filter(|old| {
            !next.shards.iter().any(|new| {
                new.index == old.index && new.node == old.node && new.digest == old.digest
            })
        })
        .copied()
        .collect();

    Ok(MigrationPlan {
        blob: manifest.blob,
        from: manifest.policy,
        to: new_policy,
        manifest: next,
        shards: encoded.shards,
        retained,
        superseded_at_ms: now_ms,
    })
}
