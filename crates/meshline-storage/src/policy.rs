// SPDX-License-Identifier: GPL-3.0-or-later
//! 纠删编码参数（规格「4. 存储层」，ADR-0005）。
//!
//! 规格要求冗余参数可调；取哪一组由 ADR-0005 定案（k=10、m=4 为默认档）。本模块只负责校验
//! 与派生量，**参数从调用方传入**，没有任何路径在这里偷偷选一组。

use crate::StorageError;

/// 一组校验与数据块的比例。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ErasurePolicy {
    data_shards: u16,
    parity_shards: u16,
}

/// 域的大小（GF(2^16) 的元素个数）。
///
/// `reed-solomon-simd` 的常量是 `GF_ORDER = 65536`、`GF_MODULUS = 65535`、
/// `GF_POLYNOMIAL = 0x1002D`——65535 是模数，不是多项式。一组的规模上限是域的大小，
/// 不是 GF(2^8) 的 255。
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
        // 两条条件缺一不可：光看 k+m 是域阶的粗上界，编码库真正的接受规则是
        // `min(next_pow2(k), next_pow2(m)) + max(k, m) ≤ 65536`。例如 k=10, m=65526 的和
        // 正好 65536，却被编码器拒绝。
        if data_shards as u32 + parity_shards as u32 > MAX_TOTAL_SHARDS {
            return Err(StorageError::InvalidPolicy {
                reason: "total shard count exceeds the GF(2^16) element count",
            });
        }
        let small = smaller_and_larger(
            next_power_of_two(data_shards),
            next_power_of_two(parity_shards),
        )
        .0;
        let widest = if data_shards > parity_shards {
            data_shards
        } else {
            parity_shards
        };
        if small + widest as u32 > MAX_TOTAL_SHARDS {
            return Err(StorageError::InvalidPolicy {
                reason: "min(next_pow2(k), next_pow2(m)) + max(k, m) exceeds the GF(2^16) element count",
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

/// 两个值的较小者与较大者（`const fn` 里不能用 `Ord::min`/`Ord::max`）。
const fn smaller_and_larger(left: u32, right: u32) -> (u32, u32) {
    if left <= right {
        (left, right)
    } else {
        (right, left)
    }
}

/// 不小于 `value` 的最小 2 的幂（`const` 版本，供校验在编译期使用）。
const fn next_power_of_two(value: u16) -> u32 {
    let mut power = 1_u32;
    while power < value as u32 {
        power <<= 1;
    }
    power
}

#[cfg(test)]
mod tests {
    use reed_solomon_simd::ReedSolomonEncoder;

    use super::{ErasurePolicy, StorageError};

    #[test]
    fn validation_agrees_with_the_crate_on_every_sampled_pair() {
        // 我们的校验必须和编码库的 `supports` 完全一致，否则会出现「校验通过、编码器拒绝」。
        let pairs = [
            (65_535_u16, 1_u16),
            (65_534, 2),
            (32_768, 32_768),
            (32_769, 32_767),
            (10, 65_526),
            (2, 65_534),
            (60_000, 5_000),
            (64_512, 1_024),
            (10, 4),
            (32, 9),
            (1, 1),
        ];
        for (data, parity) in pairs {
            let ours = ErasurePolicy::new(data, parity).is_ok();
            let accepted = ReedSolomonEncoder::supports(usize::from(data), usize::from(parity));
            assert_eq!(ours, accepted, "k={data} m={parity}");
        }
    }

    #[test]
    fn a_sum_inside_the_field_can_still_be_refused() {
        // 和正好 65536，但 min(next_pow2(k), next_pow2(m)) + max(k, m) = 16 + 65526 > 65536。
        let error = ErasurePolicy::new(10, 65_526).err();
        assert!(matches!(error, Some(StorageError::InvalidPolicy { .. })));
    }
}
