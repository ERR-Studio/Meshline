//! 纠删编码参数（规格「4. 存储层」）。
//!
//! 规格要求冗余参数可调，用于在空间占用与可容忍的节点丢失数之间取舍，并且调参只作用于编码与
//! 分布策略。默认值、按文件大小自动调整的规则与调参后的数据迁移方式尚未确定（规格 §9 第 4
//! 项），因此这里**不提供** `Default`：没有 ADR 就没有默认参数。

use crate::StorageError;

/// 一组校验与数据块的比例。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ErasurePolicy {
    data_shards: u16,
    parity_shards: u16,
}

impl ErasurePolicy {
    /// 按数据块与校验块数量构造。
    ///
    /// # Errors
    ///
    /// 数据块或校验块为 0 时返回错误：两者都必须存在，否则要么无法重建，要么没有冗余。
    pub fn new(data_shards: u16, parity_shards: u16) -> Result<Self, StorageError> {
        if data_shards == 0 {
            return Err(StorageError::InvalidPolicy {
                reason: "data shard count must be at least 1",
            });
        }
        if parity_shards == 0 {
            return Err(StorageError::InvalidPolicy {
                reason: "parity shard count must be at least 1",
            });
        }
        Ok(Self {
            data_shards,
            parity_shards,
        })
    }

    /// 数据块数量。
    #[must_use]
    pub const fn data_shards(self) -> u16 {
        self.data_shards
    }

    /// 校验块数量。
    #[must_use]
    pub const fn parity_shards(self) -> u16 {
        self.parity_shards
    }

    /// 编码后的总分片数量。
    #[must_use]
    pub const fn total_shards(self) -> u16 {
        self.data_shards + self.parity_shards
    }

    /// 重建所需的最少分片数。
    #[must_use]
    pub const fn min_shards_to_reconstruct(self) -> u16 {
        self.data_shards
    }

    /// 可容忍的节点丢失数。
    #[must_use]
    pub const fn max_tolerable_losses(self) -> u16 {
        self.parity_shards
    }

    /// 空间放大倍数，用于运维估算。
    #[must_use]
    pub fn space_amplification(self) -> f64 {
        f64::from(self.total_shards()) / f64::from(self.data_shards)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_degenerate_policies() {
        assert!(ErasurePolicy::new(0, 4).is_err());
        assert!(ErasurePolicy::new(4, 0).is_err());
    }

    #[test]
    fn derives_reconstruction_and_loss_bounds() {
        let policy = ErasurePolicy::new(10, 4).expect("valid policy");
        assert_eq!(policy.total_shards(), 14);
        assert_eq!(policy.min_shards_to_reconstruct(), 10);
        assert_eq!(policy.max_tolerable_losses(), 4);
        assert!((policy.space_amplification() - 1.4).abs() < f64::EPSILON * 8.0);
    }
}
