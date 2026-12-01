//! 对象清单（本端账本里的记录）。
//!
//! 清单元数据是**不可变**的：它记录一次编码的参数、密文长度与每个分片的落点和摘要。改参不
//! 修改清单，而是生成一份取代它的新清单（见 [`crate::migration`]），旧清单进入宽限期。
//!
//! 重建只需要清单加任意 k 个分片：存储节点不需要理解内容，也不需要知道对象是什么。

use meshline_core::{BlobId, NodeId};

use crate::{
    ErasurePolicy, ShardDigest, StorageError,
    codec::{EncodedObject, ObjectShape},
    placement::PlacementPlan,
    store::ShardKey,
};

/// 一份对象清单的第一个世代。
pub const FIRST_GENERATION: u32 = 0;

/// 一个分片的落点与摘要。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ShardSlot {
    /// 分片序号。
    pub index: u16,
    /// 清单写入时该分片所在的节点。
    pub node: NodeId,
    /// 该分片字节的摘要。
    pub digest: ShardDigest,
}

/// 一个已存放对象的清单。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ObjectManifest {
    /// 对象标识。
    pub blob: BlobId,
    /// 清单世代：第一次写入是 0，每改参一次加一。
    ///
    /// 世代进入分片的寻址键，所以旧清单引用的分片不会被新清单覆盖，宽限期才有意义。
    pub generation: u32,
    /// 编码参数。
    pub policy: ErasurePolicy,
    /// 密文长度。
    pub ciphertext_len: u64,
    /// 每个分片的固定长度。
    pub shard_bytes: u64,
    /// 分片的落点与摘要。
    pub shards: Vec<ShardSlot>,
}

impl ObjectManifest {
    /// 由一次编码结果与分布计划拼出清单。
    ///
    /// # Errors
    ///
    /// 分片数量与分布计划不一致时返回错误：宁可拒绝写入，也不留下描述不全的清单。
    pub fn new(
        blob: BlobId,
        generation: u32,
        encoded: &EncodedObject,
        plan: &PlacementPlan,
    ) -> Result<Self, StorageError> {
        if encoded.shards.len() != plan.placements().len() {
            return Err(StorageError::Internal {
                reason: "encoded shard count does not match the placement plan",
            });
        }
        let mut shards = Vec::with_capacity(encoded.shards.len());
        for shard in &encoded.shards {
            let node = plan.node_for(shard.index).ok_or(StorageError::Internal {
                reason: "the placement plan is missing a shard index",
            })?;
            shards.push(ShardSlot {
                index: shard.index,
                node,
                digest: shard.digest,
            });
        }
        Ok(Self {
            blob,
            generation,
            policy: encoded.policy,
            ciphertext_len: encoded.ciphertext_len as u64,
            shard_bytes: encoded.shard_bytes as u64,
            shards,
        })
    }

    /// 重建门槛：至少这么多分片才能还原密文。
    #[must_use]
    pub fn threshold(&self) -> u16 {
        self.policy.min_shards_to_reconstruct()
    }

    /// 清单记录的分片总数。
    #[must_use]
    pub fn total(&self) -> u16 {
        self.policy.total_shards()
    }

    /// 把若干分片的落点改到别的节点。
    ///
    /// 清单的内容（参数、世代、摘要、长度）不可变，变的只是「这一片住在哪」：修复把分片搬到新
    /// 节点之后必须记账，否则清单指向的还是空位置。
    ///
    /// # Errors
    ///
    /// 某个序号在清单里不存在时返回错误。
    pub fn relocate(&mut self, moves: &[(u16, NodeId)]) -> Result<(), StorageError> {
        for (index, node) in moves {
            let slot = self
                .shards
                .iter_mut()
                .find(|slot| slot.index == *index)
                .ok_or(StorageError::Internal {
                    reason: "the manifest has no slot for that shard index",
                })?;
            slot.node = *node;
        }
        Ok(())
    }

    /// 某个分片的寻址键。
    #[must_use]
    pub fn key(&self, index: u16) -> ShardKey {
        ShardKey::new(self.blob, self.generation, index)
    }

    /// 某个分片序号的槽位。
    #[must_use]
    pub fn slot(&self, index: u16) -> Option<&ShardSlot> {
        self.shards.iter().find(|slot| slot.index == index)
    }

    /// 编码形状，转成编码器使用的宽度。
    ///
    /// # Errors
    ///
    /// 清单里的长度超出本机 `usize` 时返回错误。
    pub fn shape(&self) -> Result<ObjectShape, StorageError> {
        Ok(ObjectShape {
            shard_bytes: usize::try_from(self.shard_bytes).map_err(|_| StorageError::Internal {
                reason: "shard size does not fit in this machine's usize",
            })?,
            ciphertext_len: usize::try_from(self.ciphertext_len).map_err(|_| {
                StorageError::Internal {
                    reason: "ciphertext length does not fit in this machine's usize",
                }
            })?,
        })
    }

    /// 这些分片占用的总字节数（含填充与冗余），用于容量与贡献估算。
    #[must_use]
    pub fn stored_bytes(&self) -> u64 {
        self.shard_bytes * self.shards.len() as u64
    }
}

/// 一份已经被取代的清单，连同它可以被回收的时刻。
///
/// 改参之后旧分片不立刻消失：清单不可变，新清单取代旧的，旧集合按 ADR-0005 保留一个宽限期，
/// 期内仍然可以按旧清单读回内容。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SupersededManifest {
    /// 被取代的清单。
    pub manifest: ObjectManifest,
    /// 取代发生的时刻，毫秒。
    pub superseded_at_ms: u64,
}

impl SupersededManifest {
    /// 这份旧集合最早可以被回收的时刻。
    #[must_use]
    pub fn collectible_at_ms(&self) -> u64 {
        self.superseded_at_ms
            .saturating_add(crate::migration::SUPERSEDE_GRACE_MS)
    }

    /// 到了 `now_ms` 是否已过宽限期，可以回收。
    #[must_use]
    pub fn is_collectible(&self, now_ms: u64) -> bool {
        now_ms >= self.collectible_at_ms()
    }
}
