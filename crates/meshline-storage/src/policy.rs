//! 纠删编码参数（规格「4. 存储层」，ADR-0005）。
//!
//! 规格要求冗余参数可调，用于在空间占用与可容忍的节点丢失数之间取舍，且调参只作用于编码与
//! 分布策略。具体取哪一组由 ADR-0005 定案（数据块 k=10、校验块 m=4 是默认档），本模块只负责
//! 校验与派生量；**参数从调用方传入**，没有任何路径在这里偷偷选一组。

use crate::StorageError;

/// 一组校验与数据块的比例。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ErasurePolicy {
    data_shards: u16,
    parity_shards: u16,
}

/// 编码集合允许的最大分片数（k + m）。
///
/// `reed-solomon-simd` 在 **GF(2^16)** 上工作（生成多项式 65535，65536 个元素），因此一组的
/// 分片上限就是 65536 个元素——不是 GF(2^8) 的 255。这个数不是猜的：`policy::tests` 里有断言
/// 用编码库自己的 `supports` 钉住它，`supports(65535, 1)` 为真、`supports(65536, 1)` 为假。
///
/// 注意 `u16` 存得下每个分片的**序号**（0…65535），但存不下**总数** 65536，所以计数用 `u32`。
pub const MAX_TOTAL_SHARDS: u32 = 65_536;

impl ErasurePolicy {
    /// 按数据块与校验块数量构造。
    ///
    /// `const` 版本是为了让 ADR 里的档位表能在编译期校验；运行期用同一个函数。
    ///
    /// # Errors
    ///
    /// 数据块或校验块为 0、或总数超过 [`MAX_TOTAL_SHARDS`] 时返回错误。
    pub const fn new(data_shards: u16, parity_shards: u16) -> Result<Self, StorageError> {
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
        if data_shards as u32 + parity_shards as u32 > MAX_TOTAL_SHARDS {
            return Err(StorageError::InvalidPolicy {
                reason: "total shard count exceeds the GF(2^16) element count",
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
    ///
    /// 用 `u32`：上限 65536 比 `u16` 能表示的最大值 65535 大一，`k=65535, m=1` 是合法组合。
    #[must_use]
    pub const fn total_shards(self) -> u32 {
        self.data_shards as u32 + self.parity_shards as u32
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

    /// 丢失若干个分片后是否仍能重建。
    #[must_use]
    pub const fn tolerates_losses(self, lost: u16) -> bool {
        lost <= self.parity_shards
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
    fn the_declared_maximum_is_the_crate_maximum() {
        use reed_solomon_simd::ReedSolomonDecoder;

        // 声明的上限必须正好是编码库的能力边界：一边为真、多一个为假。
        assert!(ReedSolomonDecoder::supports(
            MAX_TOTAL_SHARDS as usize - 1,
            1
        ));
        assert!(!ReedSolomonDecoder::supports(MAX_TOTAL_SHARDS as usize, 1));
    }

    #[test]
    fn rejects_policies_beyond_the_field() {
        assert!(ErasurePolicy::new(65_535, 2).is_err());
        assert!(ErasurePolicy::new(65_535, 1).is_ok());
        assert_eq!(
            ErasurePolicy::new(65_535, 1).expect("max").total_shards(),
            65_536
        );
    }

    #[test]
    fn derives_reconstruction_and_loss_bounds() {
        let policy = ErasurePolicy::new(10, 4).expect("valid policy");
        assert_eq!(policy.total_shards(), 14);
        assert_eq!(policy.min_shards_to_reconstruct(), 10);
        assert_eq!(policy.max_tolerable_losses(), 4);
        assert!(policy.tolerates_losses(4));
        assert!(!policy.tolerates_losses(5));
        assert!((policy.space_amplification() - 1.4).abs() < f64::EPSILON * 8.0);
    }
}
