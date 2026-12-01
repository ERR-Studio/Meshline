// SPDX-License-Identifier: GPL-3.0-or-later
//! 冗余参数档位（ADR-0005 §2）。
//!
//! ADR-0005 把「多少数据块、多少校验块」定成一张按密文长度选的静态表：默认 10+4，小文件的
//! m/k 比值更高，大文件的比值更低（大文件分片多，靠更多独立节点而不是更高单组冗余）。
//!
//! 表只有一张（[`SIZE_TIERS`]），改档位只改这张表；所有公开 API 仍然要求调用方显式传入
//! [`ErasurePolicy`]，没有任何写入路径依赖这里的取值。

use crate::{ErasurePolicy, StorageError};

/// 一档冗余参数适用的密文长度上限（含）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SizeTier {
    /// 该档覆盖的最大密文字节数（含）。
    pub max_ciphertext_bytes: u64,
    /// 这一档的编码参数。
    pub policy: ErasurePolicy,
}

/// 默认数据块数（ADR-0005）。
pub const DEFAULT_DATA_SHARDS: u16 = 10;

/// 默认校验块数（ADR-0005）。
pub const DEFAULT_PARITY_SHARDS: u16 = 4;

/// 默认档：10 数据块 + 4 校验块。
pub const DEFAULT_POLICY: ErasurePolicy =
    match ErasurePolicy::new(DEFAULT_DATA_SHARDS, DEFAULT_PARITY_SHARDS) {
        Ok(policy) => policy,
        Err(_) => panic!("the ADR-0005 default policy must be valid"),
    };

/// 密文长度到冗余参数的映射表（ADR-0005 §2）。
///
/// 从上到下取第一档满足 `len <= max_ciphertext_bytes` 的；最后一档必须覆盖到 `u64::MAX`。
/// 放大倍数随长度下降：4+3（1.75×）→ 6+3（1.50×）→ 10+4（1.40×，默认）→ 16+6（1.375×）
/// → 32+9（1.281×）。条带划分见 [`crate::stripe`]，与档位是两件独立的事。
pub const SIZE_TIERS: [SizeTier; 5] = [
    SizeTier {
        max_ciphertext_bytes: 256 * 1024 - 1,
        policy: match ErasurePolicy::new(4, 3) {
            Ok(policy) => policy,
            Err(_) => panic!("tier 1 policy must be valid"),
        },
    },
    SizeTier {
        max_ciphertext_bytes: 4 * 1024 * 1024,
        policy: match ErasurePolicy::new(6, 3) {
            Ok(policy) => policy,
            Err(_) => panic!("tier 2 policy must be valid"),
        },
    },
    SizeTier {
        max_ciphertext_bytes: 256 * 1024 * 1024,
        policy: DEFAULT_POLICY,
    },
    SizeTier {
        max_ciphertext_bytes: 8 * 1024 * 1024 * 1024,
        policy: match ErasurePolicy::new(16, 6) {
            Ok(policy) => policy,
            Err(_) => panic!("tier 4 policy must be valid"),
        },
    },
    SizeTier {
        max_ciphertext_bytes: u64::MAX,
        policy: match ErasurePolicy::new(32, 9) {
            Ok(policy) => policy,
            Err(_) => panic!("tier 5 policy must be valid"),
        },
    },
];

/// ADR-0005 的默认参数。
#[must_use]
pub const fn default_policy() -> ErasurePolicy {
    DEFAULT_POLICY
}

/// 按密文长度选一档冗余参数。
#[must_use]
pub const fn policy_for_size(ciphertext_len: u64) -> ErasurePolicy {
    let mut index = 0;
    while index < SIZE_TIERS.len() {
        if ciphertext_len <= SIZE_TIERS[index].max_ciphertext_bytes {
            return SIZE_TIERS[index].policy;
        }
        index += 1;
    }
    DEFAULT_POLICY
}

/// 档位表自身一致：单调递增的覆盖范围，且没有 0 块之类的非法参数。
///
/// # Errors
///
/// 表被改坏时返回错误；`meshline-node` 可以在装配时调用它做自检。
pub fn validate_tiers() -> Result<(), StorageError> {
    let mut previous = 0_u64;
    for tier in &SIZE_TIERS {
        if tier.max_ciphertext_bytes <= previous {
            return Err(StorageError::InvalidPolicy {
                reason: "size tiers must have strictly increasing bounds",
            });
        }
        previous = tier.max_ciphertext_bytes;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tiers_are_the_ones_the_adr_tabulated() {
        let expected = [
            (256 * 1024 - 1, 4, 3),
            (4 * 1024 * 1024, 6, 3),
            (256 * 1024 * 1024, 10, 4),
            (8 * 1024 * 1024 * 1024, 16, 6),
            (u64::MAX, 32, 9),
        ];
        assert_eq!(SIZE_TIERS.len(), expected.len());
        for (tier, (max, data, parity)) in SIZE_TIERS.iter().zip(expected) {
            assert_eq!(tier.max_ciphertext_bytes, max);
            assert_eq!(tier.policy.data_shards(), data);
            assert_eq!(tier.policy.parity_shards(), parity);
        }
    }

    #[test]
    fn boundaries_fall_on_the_documented_side() {
        assert_eq!(policy_for_size(256 * 1024 - 1), SIZE_TIERS[0].policy);
        assert_eq!(policy_for_size(256 * 1024), SIZE_TIERS[1].policy);
        assert_eq!(policy_for_size(4 * 1024 * 1024), SIZE_TIERS[1].policy);
        assert_eq!(policy_for_size(4 * 1024 * 1024 + 1), DEFAULT_POLICY);
        assert_eq!(policy_for_size(256 * 1024 * 1024), DEFAULT_POLICY);
        assert_eq!(
            policy_for_size(8 * 1024 * 1024 * 1024),
            SIZE_TIERS[3].policy
        );
        assert_eq!(
            policy_for_size(8 * 1024 * 1024 * 1024 + 1),
            SIZE_TIERS[4].policy
        );
    }

    #[test]
    fn amplification_falls_as_objects_grow() {
        let amplifications: Vec<f64> = SIZE_TIERS
            .iter()
            .map(|tier| tier.policy.space_amplification())
            .collect();
        assert!(amplifications.windows(2).all(|pair| pair[0] > pair[1]));
        assert!((DEFAULT_POLICY.space_amplification() - 1.4).abs() < f64::EPSILON * 8.0);
    }

    #[test]
    fn tables_are_consistent() {
        validate_tiers().expect("tier table");
        assert_eq!(default_policy(), DEFAULT_POLICY);
    }
}
