//! 写入路径：先加密，再编码（规格 §4、C-STO-2、C-SEC-5）。
//!
//! 规格把顺序写死：完整文件先在本地加密，再对密文分片并纠删编码，最后分布到多个节点；不得先
//! 分片再在各节点上加密，也不得把明文完整副本交给任何存储节点。[`seal_and_encode`] 是这条顺序
//! 的唯一入口，而且编码器的入参类型是 [`Ciphertext`]——明文在类型上就进不去。

use meshline_core::NodeId;
use meshline_incentive::{ContributionEvent, ContributionKind, ContributionSink, IncentiveError};

use crate::{
    ErasurePolicy, StorageError,
    ciphertext::{Ciphertext, Sealed},
    codec::{EncodedObject, ErasureCoder},
};

/// 本地加密接缝。真实实现归 `meshline-crypto`（规格 §9#5 的密码算法 ADR 落地后接入）。
///
/// 契约只有两条：`seal` 只返回密文，绝不返回明文作为回退；实现不得把密钥或明文写进日志。
pub trait ContentSealer: Send + Sync {
    /// 加密一份明文。
    ///
    /// # Errors
    ///
    /// 缺少内容密钥或加密失败时返回错误。
    fn seal(&self, plaintext: &[u8]) -> Result<Sealed, StorageError>;

    /// 解开一份密文。只允许在持有内容密钥的端侧调用。
    ///
    /// # Errors
    ///
    /// 密钥不符、密文被截断或认证失败时返回错误。
    fn open(&self, sealed: &Ciphertext) -> Result<Vec<u8>, StorageError>;
}

/// 明文 → 密文 → 分片。
///
/// # Errors
///
/// 加密或编码失败时返回错误，且不会产出部分分片。
pub fn seal_and_encode(
    sealer: &dyn ContentSealer,
    coder: &dyn ErasureCoder,
    policy: ErasurePolicy,
    plaintext: &[u8],
) -> Result<EncodedObject, StorageError> {
    let sealed = sealer.seal(plaintext)?;
    coder.encode(sealed.ciphertext(), policy)
}

/// 把一次写入占用的分片字节作为存储贡献上报（规格 §8、C-INC-5）。
///
/// 只上报用量，不参与计价；费率与核验见规格 §9 第 1、6 项。
///
/// # Errors
///
/// 链客户端不可达或拒绝该事件时返回错误。
pub fn report_local_shards(
    sink: &dyn ContributionSink,
    node: NodeId,
    encoded: &EncodedObject,
) -> Result<(), IncentiveError> {
    let units = u64::try_from(encoded.byte_len()).map_err(|_| IncentiveError::Rejected {
        reason: "stored byte count does not fit in u64",
    })?;
    sink.report(ContributionEvent::new(
        ContributionKind::Storage,
        node,
        units,
    ))
}
