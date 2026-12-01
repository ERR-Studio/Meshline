//! 纠删编码（规格 §4：先对密文分片，再做 Reed-Solomon 纠删编码）。
//!
//! 编码器只吃 [`Ciphertext`]、只吐 [`Ciphertext`]，对分片将来落在哪里一无所知——分布是
//! [`crate::placement`] 的职责。编解码本身用 `reed-solomon-simd`（GF(256)），不手写伽罗瓦域
//! 算术：手写的场运算最容易悄悄写错，而且错了以后只在丢片时才暴露。
//!
//! 本模块只有接口与结果类型；GF(256) 的具体实现见 [`crate::reed_solomon`]。

use crate::{ErasurePolicy, StorageError, ciphertext::Ciphertext, shard::Shard};

/// 一份密文编码后的形状与结果。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct EncodedObject {
    /// 本次使用的编码参数。
    pub policy: ErasurePolicy,
    /// 原始密文长度；重建后据此去掉分片填充。
    pub ciphertext_len: usize,
    /// 每个分片的固定长度（含填充，至少 1 字节）。
    pub shard_bytes: usize,
    /// 全部分片，按序号排列：先是 k 个数据分片，再是 m 个校验分片。
    pub shards: Vec<Shard>,
}

/// 一份对象的编码形状：每个分片的长度与原始密文长度。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ObjectShape {
    /// 每个分片的固定长度（含填充）。
    pub shard_bytes: usize,
    /// 原始密文长度。
    pub ciphertext_len: usize,
}

impl EncodedObject {
    /// 编码形状，供重建时使用。
    #[must_use]
    pub fn shape(&self) -> ObjectShape {
        ObjectShape {
            shard_bytes: self.shard_bytes,
            ciphertext_len: self.ciphertext_len,
        }
    }

    /// 分片字节总数，用于容量估算与存储贡献上报。
    #[must_use]
    pub fn byte_len(&self) -> usize {
        self.shards.iter().map(|shard| shard.bytes.len()).sum()
    }
}

/// 纠删编码接缝。
///
/// 输入输出都是密文类型，明文在类型上进不来；`reconstruct` 也不需要密钥，因此修复与改参迁移
/// 可以在不持有内容密钥的节点上完成。
pub trait ErasureCoder: Send + Sync {
    /// 把密文切成 [`ErasurePolicy`] 规定的分片数。
    ///
    /// # Errors
    ///
    /// 参数不被编码库支持、或分片构造失败时返回错误；失败时不产出部分分片。
    fn encode(
        &self,
        ciphertext: &Ciphertext,
        policy: ErasurePolicy,
    ) -> Result<EncodedObject, StorageError>;

    /// 用任意不少于 k 个分片重建密文。
    ///
    /// 调用方负责在传入之前逐片核对摘要；这里不做摘要校验，只看形状与数量。
    ///
    /// # Errors
    ///
    /// 分片不足 k 个、分片长度不一致、序号越界或解码器拒绝该分片集合时返回错误。
    fn reconstruct(
        &self,
        policy: ErasurePolicy,
        shape: ObjectShape,
        shards: &[Shard],
    ) -> Result<Ciphertext, StorageError>;
}
