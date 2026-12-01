//! 修复（规格 §4：节点丢失时，只要仍满足重建门槛，数据应可恢复）。
//!
//! 修复只处理密文：丢了几片就按门槛重建密文，再用原参数把缺的那几片重新算出来，写到新落点。
//! 全程不需要内容密钥，因此修复可以由任何存储节点完成，也不会把明文带出密封器边界。

use std::collections::BTreeSet;

use meshline_core::BlobId;

use crate::{
    ErasurePolicy, StorageError,
    codec::ErasureCoder,
    manifest::{ObjectManifest, ShardSlot},
    placement::{self, NodeCapacity, ShardPlacement},
    read_path,
    shard::Shard,
    store::ShardStore,
};

/// 一次修复：哪些分片丢了，要重建到哪。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RepairPlan {
    /// 对象标识。
    pub blob: BlobId,
    /// 清单世代：修复补的是当前清单引用的那一代分片。
    pub generation: u32,
    /// 对象使用的编码参数，修复不改参数（改参走 [`crate::migration`]）。
    pub policy: ErasurePolicy,
    /// 已经丢失的原槽位。
    pub lost: Vec<ShardSlot>,
    /// 需要在哪个节点上重建哪一片。
    pub replacements: Vec<(ShardPlacement, Shard)>,
}

impl RepairPlan {
    /// 把重建出来的分片写回去。
    ///
    /// # Errors
    ///
    /// 任一分片搬运失败时返回错误，已经写成的分片保留。
    pub fn apply(&self, store: &dyn ShardStore) -> Result<(), StorageError> {
        for (placement, shard) in &self.replacements {
            let key = crate::store::ShardKey::new(self.blob, self.generation, placement.index);
            store.put(&placement.node, &key, &shard.bytes)?;
        }
        Ok(())
    }

    /// 这次重建涉及的分片数量。
    #[must_use]
    pub fn len(&self) -> usize {
        self.replacements.len()
    }

    /// 是否没有任何需要重建的分片。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.replacements.is_empty()
    }
}

/// 评估一个对象并给出修复计划：`Ok(None)` 表示分片齐全，不需要修复。
///
/// # Errors
///
/// 存活分片少于重建门槛时返回 [`StorageError::ThresholdNotMet`]——此时数据已经不可恢复，
/// 计划无从谈起；分片搬运或重建失败时也返回错误。
pub fn plan(
    store: &dyn ShardStore,
    coder: &dyn ErasureCoder,
    manifest: &ObjectManifest,
    nodes: &[NodeCapacity],
    seed: u64,
) -> Result<Option<RepairPlan>, StorageError> {
    let live = read_path::gather(store, manifest)?;
    let have = u16::try_from(live.len()).map_err(|_| StorageError::Internal {
        reason: "live shard count does not fit in a 16-bit index",
    })?;
    if have >= manifest.total() {
        return Ok(None);
    }
    if have < manifest.threshold() {
        return Err(StorageError::ThresholdNotMet {
            have,
            need: manifest.threshold(),
        });
    }

    let ciphertext = coder.reconstruct(manifest.policy, manifest.shape()?, &live)?;
    let encoded = coder.encode(&ciphertext, manifest.policy)?;
    let alive: BTreeSet<u16> = live.iter().map(|shard| shard.index).collect();
    let lost = manifest
        .shards
        .iter()
        .filter(|slot| !alive.contains(&slot.index))
        .copied()
        .collect::<Vec<_>>();

    let placements = placement::plan(manifest.policy, encoded.shard_bytes, nodes, seed)?;
    let mut replacements = Vec::with_capacity(lost.len());
    for slot in &lost {
        let node = placements
            .node_for(slot.index)
            .ok_or(StorageError::Internal {
                reason: "the repair placement is missing a shard index",
            })?;
        let shard = encoded
            .shards
            .iter()
            .find(|shard| shard.index == slot.index)
            .ok_or(StorageError::Internal {
                reason: "the re-encoded object is missing a shard",
            })?;
        replacements.push((
            ShardPlacement {
                index: slot.index,
                node,
            },
            shard.clone(),
        ));
    }

    Ok(Some(RepairPlan {
        blob: manifest.blob,
        generation: manifest.generation,
        policy: manifest.policy,
        lost,
        replacements,
    }))
}
