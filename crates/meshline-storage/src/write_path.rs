// SPDX-License-Identifier: GPL-3.0-or-later
//! 写入路径：先加密，再编码（规格 §4、C-STO-2、C-SEC-5）。
//!
//! 规格把顺序写死：完整文件先在本地加密，再对密文分片并纠删编码，最后分布到多个节点；不得先
//! 分片再在各节点上加密，也不得把明文完整副本交给任何存储节点。[`seal_and_encode`] 是这条顺序
//! 的唯一入口，而且编码器的入参类型是 [`Ciphertext`]——明文在类型上就进不去。

use meshline_core::{BlobId, NodeId};
use meshline_incentive::{ContributionEvent, ContributionKind, ContributionSink, IncentiveError};

use crate::{
    ErasurePolicy, StorageError,
    ciphertext::{Ciphertext, Sealed},
    codec::{EncodedObject, ErasureCoder},
    ledger::ManagedObject,
    manifest::{FIRST_GENERATION, ObjectManifest},
    placement,
    service::StorageService,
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

impl StorageService {
    /// 存放一份已经封好的密文。
    ///
    /// # Errors
    ///
    /// 编码、分布或分片搬运失败时返回错误；此时不会留下清单。
    pub async fn store_ciphertext(
        &self,
        ciphertext: &Ciphertext,
        policy: ErasurePolicy,
    ) -> Result<ObjectManifest, StorageError> {
        let blob = self.ids.mint(ciphertext);
        let encoded = self.coder.encode(ciphertext, policy)?;
        self.publish(blob, encoded).await
    }

    /// 存放一份明文：先本地加密，再对密文分片与纠删编码（C-STO-2 的顺序）。
    ///
    /// # Errors
    ///
    /// 加密、编码、分布或分片搬运失败时返回错误；明文不会以任何形式离开本端。
    pub async fn store_plaintext(
        &self,
        sealer: &dyn ContentSealer,
        plaintext: &[u8],
        policy: ErasurePolicy,
    ) -> Result<ObjectManifest, StorageError> {
        let sealed = sealer.seal(plaintext)?;
        let ciphertext = sealed.ciphertext();
        let blob = self.ids.mint(ciphertext);
        let encoded = self.coder.encode(ciphertext, policy)?;
        self.publish(blob, encoded).await
    }

    async fn publish(
        &self,
        blob: BlobId,
        encoded: EncodedObject,
    ) -> Result<ObjectManifest, StorageError> {
        let stripe_count = encoded.stripe_count()?;
        let shard_bytes = encoded
            .stripes
            .first()
            .ok_or(StorageError::Internal {
                reason: "the encoder produced no stripes",
            })?
            .shard_bytes;
        // 落点每次写入时重新问一次：联系人会变，对端容量也会变。
        let nodes = self.peers.nodes().await;
        let plan = placement::plan(encoded.policy, shard_bytes, stripe_count, &nodes, self.seed)?;
        let manifest = ObjectManifest::new(blob, FIRST_GENERATION, &encoded, &plan)?;
        for stripe in &encoded.stripes {
            for shard in &stripe.shards {
                let node =
                    plan.node_for(stripe.index, shard.index)
                        .ok_or(StorageError::Internal {
                            reason: "the placement plan is missing a shard index",
                        })?;
                let key = manifest.key(stripe.index, shard.index);
                self.store.put(&node, &key, &shard.bytes).await?;
            }
        }
        self.objects.insert(
            blob,
            ManagedObject {
                current: manifest.clone(),
                superseded: Vec::new(),
                deleted: None,
                next_generation: FIRST_GENERATION.saturating_add(1),
            },
        )?;
        Ok(manifest)
    }
}
