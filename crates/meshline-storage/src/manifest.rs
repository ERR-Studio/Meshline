// SPDX-License-Identifier: GPL-3.0-or-later
//! 对象清单（本端账本里的记录）。
//!
//! 清单元数据是**不可变**的：它记录一次编码的参数、条带划分、密文长度，以及每条条带里每个分片
//! 的落点和摘要。改参不修改清单，而是生成一份取代它的新清单（见 [`crate::migration`]）。
//!
//! 重建只需要清单加每条条带任意 k 个分片：存储节点不需要理解内容，也不需要知道对象是什么。

use meshline_core::{BlobId, NodeId};

use crate::{
    ErasurePolicy, ShardDigest, StorageError,
    codec::{EncodedObject, StripeShape},
    placement::{PlacementPlan, ShardPlacement},
    store::ShardKey,
};

/// 一份对象清单的第一个世代。
pub const FIRST_GENERATION: u32 = 0;

/// 一个分片的落点与摘要（序号是条带内的序号）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ShardSlot {
    /// 分片在条带内的序号。
    pub index: u16,
    /// 清单写入时该分片所在的节点。
    pub node: NodeId,
    /// 该分片字节的摘要。
    pub digest: ShardDigest,
}

/// 一条条带的布局：分片尺寸与每个分片的落点。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct StripeLayout {
    /// 条带序号。
    pub index: u16,
    /// 这条条带里每个分片的字节数。
    pub shard_bytes: u64,
    /// 分片的落点与摘要，按序号排列。
    pub slots: Vec<ShardSlot>,
}

impl StripeLayout {
    /// 这条条带的形状。
    #[must_use]
    pub fn shape(&self) -> StripeShape {
        StripeShape {
            index: self.index,
            shard_bytes: self.shard_bytes as usize,
        }
    }

    /// 某个序号的分片槽位。
    #[must_use]
    pub fn slot(&self, index: u16) -> Option<&ShardSlot> {
        self.slots.iter().find(|slot| slot.index == index)
    }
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
    /// 条带数（ADR-0005：重建必需，缺了无法判断一片属于哪条条带）。
    pub stripe_count: u16,
    /// 每条条带的布局，按序号排列。
    pub stripes: Vec<StripeLayout>,
}

impl ObjectManifest {
    /// 由一次编码结果与分布计划拼出清单。
    ///
    /// # Errors
    ///
    /// 条带数或分片数与分布计划不一致时返回错误：宁可拒绝写入，也不留下描述不全的清单。
    pub fn new(
        blob: BlobId,
        generation: u32,
        encoded: &EncodedObject,
        plan: &PlacementPlan,
    ) -> Result<Self, StorageError> {
        if encoded.stripes.len() != plan.stripes().len() {
            return Err(StorageError::Internal {
                reason: "encoded stripe count does not match the placement plan",
            });
        }
        let mut stripes = Vec::with_capacity(encoded.stripes.len());
        for stripe in &encoded.stripes {
            if stripe.shards.len() != plan.stripe(stripe.index).map_or(0, <[ShardPlacement]>::len) {
                return Err(StorageError::Internal {
                    reason: "encoded shard count does not match the placement plan",
                });
            }
            let mut slots = Vec::with_capacity(stripe.shards.len());
            for shard in &stripe.shards {
                let node =
                    plan.node_for(stripe.index, shard.index)
                        .ok_or(StorageError::Internal {
                            reason: "the placement plan is missing a shard index",
                        })?;
                slots.push(ShardSlot {
                    index: shard.index,
                    node,
                    digest: shard.digest,
                });
            }
            stripes.push(StripeLayout {
                index: stripe.index,
                shard_bytes: stripe.shard_bytes as u64,
                slots,
            });
        }
        Ok(Self {
            blob,
            generation,
            policy: encoded.policy,
            ciphertext_len: encoded.ciphertext_len as u64,
            stripe_count: encoded.stripe_count()?,
            stripes,
        })
    }

    /// 重建一条条带所需的最少分片数。
    #[must_use]
    pub fn threshold(&self) -> u16 {
        self.policy.min_shards_to_reconstruct()
    }

    /// 某条条带的布局。
    #[must_use]
    pub fn stripe(&self, index: u16) -> Option<&StripeLayout> {
        self.stripes.iter().find(|stripe| stripe.index == index)
    }

    /// 某条条带的形状。
    ///
    /// # Errors
    ///
    /// 条带不存在时返回错误。
    pub fn shape(&self, stripe: u16) -> Result<crate::codec::StripeShape, StorageError> {
        self.stripe(stripe)
            .map(StripeLayout::shape)
            .ok_or(StorageError::Internal {
                reason: "the manifest has no such stripe",
            })
    }

    /// 某个分片的寻址键。
    #[must_use]
    pub fn key(&self, stripe: u16, index: u16) -> ShardKey {
        ShardKey::new(self.blob, self.generation, stripe, index)
    }

    /// 把若干分片搬到别的节点；参数是 `(条带, 分片序号, 新节点)`。
    ///
    /// 清单的内容（参数、世代、摘要、长度）不可变，变的只是「这一片住在哪」：修复把分片搬到新
    /// 节点之后必须记账，否则清单指向的还是空位置。
    ///
    /// # Errors
    ///
    /// 某个槽位在清单里不存在时返回错误。
    pub fn relocate(&mut self, moves: &[(u16, u16, NodeId)]) -> Result<(), StorageError> {
        for (stripe, index, node) in moves {
            let layout = self
                .stripes
                .iter_mut()
                .find(|layout| layout.index == *stripe)
                .ok_or(StorageError::Internal {
                    reason: "the manifest has no such stripe",
                })?;
            let slot = layout
                .slots
                .iter_mut()
                .find(|slot| slot.index == *index)
                .ok_or(StorageError::Internal {
                    reason: "the manifest has no slot for that shard index",
                })?;
            slot.node = *node;
        }
        Ok(())
    }

    /// 全部分片的字节总数（含填充与冗余），用于容量与贡献估算。
    #[must_use]
    pub fn stored_bytes(&self) -> u64 {
        self.stripes
            .iter()
            .map(|stripe| stripe.shard_bytes * stripe.slots.len() as u64)
            .sum()
    }
}
