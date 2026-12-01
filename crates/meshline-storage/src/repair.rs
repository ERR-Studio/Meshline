// SPDX-License-Identifier: GPL-3.0-or-later
//! 修复（规格 §4：节点丢失时，只要仍满足重建门槛，数据应可恢复）。
//!
//! 修复只处理密文：某条条带丢了几片，就按门槛重建那一条的密文，再用**该条原有的形状**把缺的
//! 分片重新算出来，写到新落点。全程不需要内容密钥，因此修复可以由任何存储节点完成，也不会把
//! 明文带出密封器边界。

use meshline_core::{BlobId, NodeId};

use crate::{
    StorageError,
    ciphertext::Ciphertext,
    codec::ErasureCoder,
    manifest::ObjectManifest,
    placement::NodeCapacity,
    read_path,
    shard::Shard,
    store::{ShardKey, ShardStore},
};

/// 一片需要重建的分片：哪条条带、条带内序号、落在哪个节点。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RepairTarget {
    /// 条带序号。
    pub stripe: u16,
    /// 条带内的分片序号。
    pub index: u16,
    /// 节点：在 `lost` 里是原来的落点，在 `replacements` 里是新的落点。
    pub node: NodeId,
}

/// 一次修复：哪些分片丢了，要重建到哪。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RepairPlan {
    /// 对象标识。
    pub blob: BlobId,
    /// 清单世代：修复补的是当前清单引用的那一代分片。
    pub generation: u32,
    /// 已经丢失的原落点。
    pub lost: Vec<RepairTarget>,
    /// 需要在哪个节点上重建哪一片。
    pub replacements: Vec<(RepairTarget, Shard)>,
}

impl RepairPlan {
    /// 把重建出来的分片写回去。
    ///
    /// # Errors
    ///
    /// 任一分片搬运失败时返回错误，已经写成的分片保留。
    pub async fn apply(&self, store: &dyn ShardStore) -> Result<(), StorageError> {
        for (target, shard) in &self.replacements {
            let key = ShardKey::new(self.blob, self.generation, target.stripe, target.index);
            store.put(&target.node, &key, &shard.bytes).await?;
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

/// 评估一个对象并给出修复计划：`Ok(None)` 表示每条条带的分片都齐全。
///
/// # Errors
///
/// 任一条条带的存活分片少于重建门槛时返回 [`StorageError::ThresholdNotMet`]——此时数据已经
/// 不可恢复。节点连不上或被搬走后由 `apply_repair` 写进新清单，读路径才不会对着旧落点空找。
pub async fn plan(
    store: &dyn ShardStore,
    coder: &dyn ErasureCoder,
    manifest: &ObjectManifest,
    nodes: &[NodeCapacity],
    seed: u64,
) -> Result<Option<RepairPlan>, StorageError> {
    let mut lost = Vec::new();
    let mut replacements = Vec::new();

    for layout in &manifest.stripes {
        let sample = read_path::sample_stripe(store, manifest, layout).await?;
        let have = sample.shards.len();
        if have >= layout.slots.len() {
            continue;
        }
        let need = manifest.threshold();
        if have < usize::from(need) {
            // 小于门槛时计数必然小于 k ≤ 65535，压成 u16 是安全的；健康分组可以有 65536 片。
            return Err(StorageError::ThresholdNotMet {
                have: have as u16,
                need,
            });
        }

        let stripe_bytes = coder.reconstruct(manifest.policy, layout.shape(), &sample.shards)?;
        let encoded = coder.encode_stripe(
            layout.shape(),
            &Ciphertext::from_sealed_bytes(stripe_bytes),
            manifest.policy,
        )?;
        let alive: Vec<u16> = sample.shards.iter().map(|shard| shard.index).collect();
        let missing: Vec<&crate::manifest::ShardSlot> = layout
            .slots
            .iter()
            .filter(|slot| !alive.contains(&slot.index))
            .collect();
        if missing.is_empty() {
            continue;
        }

        let indexes = missing.iter().map(|slot| slot.index).collect::<Vec<_>>();
        let targets = crate::repair_targets::replacement_nodes(
            manifest, layout, &sample, nodes, seed, &indexes,
        )?;
        for (slot, node) in missing.into_iter().zip(targets) {
            let shard = encoded
                .shards
                .iter()
                .find(|shard| shard.index == slot.index)
                .ok_or(StorageError::Internal {
                    reason: "the re-encoded stripe is missing a shard",
                })?;
            lost.push(RepairTarget {
                stripe: layout.index,
                index: slot.index,
                node: slot.node,
            });
            replacements.push((
                RepairTarget {
                    stripe: layout.index,
                    index: slot.index,
                    node,
                },
                shard.clone(),
            ));
        }
    }

    if replacements.is_empty() {
        return Ok(None);
    }
    Ok(Some(RepairPlan {
        blob: manifest.blob,
        generation: manifest.generation,
        lost,
        replacements,
    }))
}
