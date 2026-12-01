// SPDX-License-Identifier: GPL-3.0-or-later
//! 软删除（规格 §4、C-MSG-4）：本端隐藏，链上留痕，不做远程擦除。
//!
//! 删除只改本端的可见性并留下链上痕迹：清单照旧留在账本里，分片一个也不动，也没有任何通知
//! 其他节点删除的入口——[`crate::store::ShardStore`] 上根本没有删除方法。

use meshline_core::BlobId;
use meshline_incentive::{ChainClient, ChainReceipt, IncentiveError, TombstoneTarget};

use crate::{StorageError, service::StorageService};

/// 本端可见性。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Visibility {
    /// 正常显示。
    Visible,
    /// 已软删除，本端隐藏。
    Hidden,
}

/// 一次软删除的本地记录。
///
/// 记录存在本身就说明「这条内容曾经存在过」：删掉的是可见性，不是事实。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SoftDelete {
    /// 被软删除的对象。
    pub blob: BlobId,
    /// 本端隐藏的时刻，毫秒。
    pub at_ms: u64,
}

impl SoftDelete {
    /// 记录一次软删除。
    #[must_use]
    pub const fn new(blob: BlobId, at_ms: u64) -> Self {
        Self { blob, at_ms }
    }

    /// 软删除之后该对象的可见性。
    #[must_use]
    pub const fn visibility(self) -> Visibility {
        Visibility::Hidden
    }
}

/// 为软删除留下链上痕迹。
///
/// 只留痕，不构成撤回：它证明「本端隐藏了这份内容」，不代表网络里的副本被擦除。
///
/// # Errors
///
/// 链客户端未同步或拒绝该标记时返回错误。
pub fn record_tombstone(
    chain: &dyn ChainClient,
    blob: &BlobId,
) -> Result<ChainReceipt, IncentiveError> {
    chain.record_tombstone(TombstoneTarget::Blob(*blob))
}

impl StorageService {
    /// 软删除：先留链上痕迹，再把对象标记为本端隐藏。
    ///
    /// 顺序是刻意的：链上没成功就不隐藏，避免出现「本地看不见、账上也没有」的中间状态。分片
    /// 一个也不动——规格禁止远程擦除，本 crate 也没有这样的入口。
    ///
    /// # Errors
    ///
    /// 对象不存在时返回 `Ok(None)`；链客户端拒绝该标记时返回 [`StorageError::Chain`]。
    pub fn soft_delete(
        &self,
        blob: &BlobId,
        at_ms: u64,
        chain: &dyn ChainClient,
    ) -> Result<Option<SoftDelete>, StorageError> {
        if self.record(blob)?.is_none() {
            return Ok(None);
        }
        record_tombstone(chain, blob).map_err(|_| StorageError::Chain)?;
        let record = SoftDelete::new(*blob, at_ms);
        self.objects.with_mut(blob, |object| {
            object.deleted = Some(record);
            Ok(())
        })?;
        Ok(Some(record))
    }
}

#[cfg(test)]
mod tests {
    use meshline_incentive::ChainReceipt;

    use super::*;

    struct RecordingChain;

    impl ChainClient for RecordingChain {
        fn submit_contribution(
            &self,
            _event: &meshline_incentive::ContributionEvent,
        ) -> Result<ChainReceipt, IncentiveError> {
            Ok(ChainReceipt { height: 1 })
        }

        fn record_tombstone(
            &self,
            target: TombstoneTarget,
        ) -> Result<ChainReceipt, IncentiveError> {
            match target {
                TombstoneTarget::Blob(_) => Ok(ChainReceipt { height: 7 }),
                TombstoneTarget::Message(_) => Err(IncentiveError::Rejected {
                    reason: "this test only covers blobs",
                }),
            }
        }
    }

    #[test]
    fn tombstone_targets_the_blob_and_hides_locally() {
        let blob = BlobId::from_bytes([3; BlobId::LEN]);
        let receipt = record_tombstone(&RecordingChain, &blob).expect("tombstone");
        assert_eq!(receipt.height, 7);

        let record = SoftDelete::new(blob, 1_700_000_000_000);
        assert_eq!(record.visibility(), Visibility::Hidden);
        assert_eq!(record.blob, blob);
    }
}
