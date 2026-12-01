// SPDX-License-Identifier: GPL-3.0-or-later
//! 读取路径：逐条条带凑 k 个分片、核摘要、重建，然后拼接、解密（规格 §4、C-STO-4）。
//!
//! 失败一律关闭：任一条条带的健康分片少于 k 就报 [`StorageError::ThresholdNotMet`]，摘要不符
//! 就报 [`StorageError::DigestMismatch`]，不存在「先返回能读的部分」这种降级。

use meshline_core::NodeId;

use crate::{
    StorageError,
    ciphertext::Ciphertext,
    codec::ErasureCoder,
    manifest::{ObjectManifest, StripeLayout},
    shard::Shard,
    store::ShardStore,
    write_path::ContentSealer,
};

/// 一条条带的取样结果。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct StripeSample {
    /// 条带序号。
    pub index: u16,
    /// 取回并校验通过的存活分片。
    pub shards: Vec<Shard>,
    /// 连不上的节点。修复要避开它们——把重建的分片再放到一个失联节点上等于没修。
    pub unreachable: Vec<NodeId>,
}

/// 取回一条条带仍然存在的分片，并逐片核对清单里的摘要。
///
/// 取不到的分片留空交给门槛判定：节点上没有这一片，和节点根本不可达，对读取是同一件事——
/// 只要健康分片仍够 k 个就得读出来（C-STO-5）。摘要不符则立刻失败：损坏比缺失更值得报警。
///
/// # Errors
///
/// 某一片的字节与摘要不符时返回错误。
pub async fn sample_stripe(
    store: &dyn ShardStore,
    manifest: &ObjectManifest,
    layout: &StripeLayout,
) -> Result<StripeSample, StorageError> {
    let mut shards = Vec::with_capacity(layout.slots.len());
    let mut unreachable = Vec::new();
    for slot in &layout.slots {
        let key = manifest.key(layout.index, slot.index);
        let shard_bytes = usize::try_from(layout.shard_bytes).unwrap_or(usize::MAX);
        let bytes = match store.get(&slot.node, &key, slot.digest, shard_bytes).await {
            Ok(Some(bytes)) => bytes,
            Ok(None) => continue,
            Err(StorageError::DigestMismatch { index }) => {
                // 损坏不是「取不到」：把一段与清单不符的字节当成缺片放过去，等于让损坏悄悄
                // 降级成一次容量不足。这里立刻失败关闭。
                return Err(StorageError::DigestMismatch { index });
            }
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
    Ok(StripeSample {
        index: layout.index,
        shards,
        unreachable,
    })
}

/// 取回全部条带里仍然存在的分片。
///
/// # Errors
///
/// 某一片的字节与摘要不符时返回错误。
pub async fn sample(
    store: &dyn ShardStore,
    manifest: &ObjectManifest,
) -> Result<Vec<StripeSample>, StorageError> {
    let mut samples = Vec::with_capacity(manifest.stripes.len());
    for layout in &manifest.stripes {
        samples.push(sample_stripe(store, manifest, layout).await?);
    }
    Ok(samples)
}

/// 按清单重建密文。
///
/// # Errors
///
/// 任一条条带的可用分片少于门槛，或重建失败时返回错误。
pub async fn recover_ciphertext(
    store: &dyn ShardStore,
    coder: &dyn ErasureCoder,
    manifest: &ObjectManifest,
) -> Result<Ciphertext, StorageError> {
    let mut bytes = Vec::new();
    for layout in &manifest.stripes {
        let sample = sample_stripe(store, manifest, layout).await?;
        let have = sample.shards.len();
        let need = manifest.threshold();
        if have < usize::from(need) {
            // 这里一定装得下：小于门槛就意味着小于 k ≤ 65535。分片总数可以是 65536，所以
            // 健康时的计数不能先压成 u16。
            return Err(StorageError::ThresholdNotMet {
                have: have as u16,
                need,
            });
        }
        bytes.extend(coder.reconstruct(manifest.policy, layout.shape(), &sample.shards)?);
    }

    let len = usize::try_from(manifest.ciphertext_len).map_err(|_| StorageError::Internal {
        reason: "ciphertext length does not fit in this machine's usize",
    })?;
    if bytes.len() < len {
        return Err(StorageError::Decode {
            reason: "reconstructed data is shorter than the recorded ciphertext length",
        });
    }
    bytes.truncate(len);
    Ok(Ciphertext::from_sealed_bytes(bytes))
}

/// 取回明文：重建密文之后才解密，解密只发生在持有密钥的端侧。
///
/// # Errors
///
/// 重建失败，或密文无法用当前密钥解开时返回错误。
pub async fn recover_plaintext(
    store: &dyn ShardStore,
    coder: &dyn ErasureCoder,
    sealer: &dyn ContentSealer,
    manifest: &ObjectManifest,
) -> Result<Vec<u8>, StorageError> {
    let ciphertext = recover_ciphertext(store, coder, manifest).await?;
    sealer.open(&ciphertext)
}
