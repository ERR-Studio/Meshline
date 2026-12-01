//! 读取路径：凑 k 个分片、逐片校验摘要、重建密文、在端侧解密（规格 §4、C-STO-4）。
//!
//! 失败一律关闭：少一个分片就报 [`StorageError::ThresholdNotMet`]，摘要不符就报
//! [`StorageError::DigestMismatch`]，不存在「先返回能读的部分」这种降级。

use meshline_core::NodeId;

use crate::{
    StorageError, ciphertext::Ciphertext, codec::ErasureCoder, manifest::ObjectManifest,
    shard::Shard, store::ShardStore, write_path::ContentSealer,
};

/// 一次取样的结果。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Sample {
    /// 取回并校验通过的存活分片。
    pub shards: Vec<Shard>,
    /// 连不上的节点。取样记下它们，是因为修复要避开它们——把重建的分片再放到一个失联节点上等于
    /// 没修。
    pub unreachable: Vec<NodeId>,
}

/// 取回仍然存在的分片，并逐片核对清单里的摘要。
///
/// 取不到的分片留空交给门槛判定：节点上没有这一片，和节点根本不可达，对读取是同一件事——
/// 只要健康分片仍够 k 个就得读出来（C-STO-5）。摘要不符则立刻失败：损坏比缺失更值得报警。
///
/// # Errors
///
/// 某一片的字节与摘要不符时返回错误。
pub fn sample(store: &dyn ShardStore, manifest: &ObjectManifest) -> Result<Sample, StorageError> {
    let mut shards = Vec::with_capacity(manifest.shards.len());
    let mut unreachable = Vec::new();
    for slot in &manifest.shards {
        let bytes = match store.get(&slot.node, &manifest.key(slot.index)) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => continue,
            Err(_) => {
                if !unreachable.contains(&slot.node) {
                    unreachable.push(slot.node);
                }
                continue;
            }
        };
        let shard = Shard {
            index: slot.index,
            bytes,
            digest: slot.digest,
        };
        if !shard.verify() {
            return Err(StorageError::DigestMismatch { index: slot.index });
        }
        shards.push(shard);
    }
    shards.sort_unstable_by_key(|shard| shard.index);
    Ok(Sample {
        shards,
        unreachable,
    })
}

/// 只要分片、不要失联名单的便捷形式。
///
/// # Errors
///
/// 某一片的字节与摘要不符时返回错误。
pub fn gather(
    store: &dyn ShardStore,
    manifest: &ObjectManifest,
) -> Result<Vec<Shard>, StorageError> {
    Ok(sample(store, manifest)?.shards)
}

/// 按清单重建密文。
///
/// # Errors
///
/// 可用分片少于门槛，或重建失败时返回错误。
pub fn recover_ciphertext(
    store: &dyn ShardStore,
    coder: &dyn ErasureCoder,
    manifest: &ObjectManifest,
) -> Result<Ciphertext, StorageError> {
    let shards = gather(store, manifest)?;
    let have = u16::try_from(shards.len()).map_err(|_| StorageError::Internal {
        reason: "live shard count does not fit in a 16-bit index",
    })?;
    let need = manifest.threshold();
    if have < need {
        return Err(StorageError::ThresholdNotMet { have, need });
    }
    coder.reconstruct(manifest.policy, manifest.shape()?, &shards)
}

/// 取回明文：重建密文之后才解密，解密只发生在持有密钥的端侧。
///
/// # Errors
///
/// 重建失败，或密文无法用当前密钥解开时返回错误。
pub fn recover_plaintext(
    store: &dyn ShardStore,
    coder: &dyn ErasureCoder,
    sealer: &dyn ContentSealer,
    manifest: &ObjectManifest,
) -> Result<Vec<u8>, StorageError> {
    let ciphertext = recover_ciphertext(store, coder, manifest)?;
    sealer.open(&ciphertext)
}
