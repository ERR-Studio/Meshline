// SPDX-License-Identifier: GPL-3.0-or-later
//! 纠删编码接缝（规格 §4：先对密文分片，再做 Reed-Solomon 纠删编码）。
//!
//! 编码器只吃 [`Ciphertext`]、只吐密文分片，对分片将来落在哪里一无所知——分布是
//! [`crate::placement`] 的职责，条带划分是 [`crate::stripe`] 的职责。
//!
//! 一条**条带**就是一组 k+m 分片；大对象按 ADR-0005 切成若干条带，每条各自编码。
//! 本模块只有接口与结果类型；GF(2^16) 的具体实现见 [`crate::reed_solomon`]。

use crate::{ErasurePolicy, StorageError, ciphertext::Ciphertext, shard::Shard};

/// 一条条带的编码结果。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Stripe {
    /// 条带序号，从 0 开始。
    pub index: u16,
    /// 这条条带里每个分片的字节数（最后一条也补齐到同样大小）。
    pub shard_bytes: usize,
    /// 全部分片：先是 k 个数据分片，再是 m 个校验分片。
    pub shards: Vec<Shard>,
}

impl Stripe {
    /// 这条条带的形状，重建与重新编码时用。
    #[must_use]
    pub fn shape(&self) -> StripeShape {
        StripeShape {
            index: self.index,
            shard_bytes: self.shard_bytes,
        }
    }
}

/// 一份密文编码后的全部条带。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct EncodedObject {
    /// 本次使用的编码参数。
    pub policy: ErasurePolicy,
    /// 原始密文长度；重建后据此去掉条带尾部与分片的填充。
    pub ciphertext_len: usize,
    /// 全部条带，按序号排列，至少一条。
    pub stripes: Vec<Stripe>,
}

impl EncodedObject {
    /// 条带数，写进清单供重建使用。
    ///
    /// # Errors
    ///
    /// 条带数超出 `u16` 时返回错误；[`crate::stripe::plan`] 已经在编码前拦过这一种情况。
    pub fn stripe_count(&self) -> Result<u16, StorageError> {
        u16::try_from(self.stripes.len()).map_err(|_| StorageError::Encode {
            reason: "stripe count does not fit in 16 bits",
        })
    }

    /// 分片字节总数，用于容量估算与存储贡献上报。
    #[must_use]
    pub fn byte_len(&self) -> usize {
        self.stripes
            .iter()
            .flat_map(|stripe| stripe.shards.iter())
            .map(|shard| shard.bytes.len())
            .sum()
    }
}

/// 一条条带的形状，重建时由清单还原。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct StripeShape {
    /// 条带序号。
    pub index: u16,
    /// 这条条带里每个分片的字节数。
    pub shard_bytes: usize,
}

/// 纠删编码接缝。
///
/// 输入输出都是密文类型，明文在类型上进不来；`reconstruct` 也不需要密钥，因此修复与改参迁移
/// 可以在不持有内容密钥的节点上完成。
pub trait ErasureCoder: Send + Sync {
    /// 把密文按 ADR-0005 切成条带并逐条编码。
    ///
    /// # Errors
    ///
    /// 参数不被编码库支持、条带数超出范围，或分片构造失败时返回错误；失败时不产出部分条带。
    fn encode(
        &self,
        ciphertext: &Ciphertext,
        policy: ErasurePolicy,
    ) -> Result<EncodedObject, StorageError>;

    /// 按给定形状重新编码一条条带。
    ///
    /// 修复用它：清单已经固定了这一条的分片尺寸，重新编码必须按同一个形状来，否则算出来的分片
    /// 与清单里的摘要对不上。`bytes` 不足一个整条带时按 0 补齐。
    ///
    /// # Errors
    ///
    /// 字节数超过 `k × shard_bytes`、或编码库拒绝该参数组合时返回错误。
    fn encode_stripe(
        &self,
        shape: StripeShape,
        bytes: &Ciphertext,
        policy: ErasurePolicy,
    ) -> Result<Stripe, StorageError>;

    /// 用一条条带的任意不少于 k 个分片重建它的密文字节（含填充）。
    ///
    /// 调用方负责在传入之前逐片核对摘要，并按 `ciphertext_len` 截断拼接后的结果。
    ///
    /// # Errors
    ///
    /// 分片不足 k 个、分片长度不一致、序号越界或解码器拒绝该分片集合时返回错误。
    fn reconstruct(
        &self,
        policy: ErasurePolicy,
        shape: StripeShape,
        shards: &[Shard],
    ) -> Result<Vec<u8>, StorageError>;
}
