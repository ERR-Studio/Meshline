//! 冗余参数档位（ADR-0005）。
//!
//! 规格 C-STO-5 把「多少数据块、多少校验块」交给 ADR；ADR-0005 的结论在这里落成一张档位表：
//! 默认 10+4，并且**密文越小、校验块占比越高**——小对象的分片本来就小，多两块校验换来的容忍度
//! 几乎不要钱，而元数据级对象恰恰最怕节点丢失。
//!
//! 表只有一张（[`SIZE_TIERS`]），改档位只改这张表；所有公开 API 仍然要求调用方显式传入
//! [`ErasurePolicy`]，没有任何写入路径依赖这里的取值。

use crate::{ErasurePolicy, StorageError};

/// 一档冗余参数适用的密文长度上限。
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

/// 密文长度到冗余参数的映射表（ADR-0005，可调）。
///
/// 从上到下取第一档满足 `len <= max_ciphertext_bytes` 的；最后一档必须覆盖到 `u64::MAX`。
/// 校验块占比随长度单调下降：2+4（放大 3.0 倍，容忍 4/6）→ 4+4（2.0 倍）→ 8+4（1.5 倍）
/// → 10+4（1.4 倍，默认档）→ 16+6（1.375 倍，容忍 6/22）。
pub const SIZE_TIERS: [SizeTier; 5] = [
    SizeTier {
        max_ciphertext_bytes: 1024,
        policy: match ErasurePolicy::new(2, 4) {
            Ok(policy) => policy,
            Err(_) => panic!("tier 1 policy must be valid"),
        },
    },
    SizeTier {
        max_ciphertext_bytes: 16 * 1024,
        policy: match ErasurePolicy::new(4, 4) {
            Ok(policy) => policy,
            Err(_) => panic!("tier 2 policy must be valid"),
        },
    },
    SizeTier {
        max_ciphertext_bytes: 1024 * 1024,
        policy: match ErasurePolicy::new(8, 4) {
            Ok(policy) => policy,
            Err(_) => panic!("tier 3 policy must be valid"),
        },
    },
    SizeTier {
        max_ciphertext_bytes: 64 * 1024 * 1024,
        policy: DEFAULT_POLICY,
    },
    SizeTier {
        max_ciphertext_bytes: u64::MAX,
        policy: match ErasurePolicy::new(16, 6) {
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

/// 校验档位表自身一致：单调递增的覆盖范围，且没有 0 块之类的非法参数。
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
    fn default_is_ten_plus_four_and_sits_in_the_middle_tier() {
        let policy = default_policy();
        assert_eq!(policy.data_shards(), 10);
        assert_eq!(policy.parity_shards(), 4);
        assert_eq!(policy_for_size(1024 * 1024 + 1), policy);
        assert_eq!(policy_for_size(64 * 1024 * 1024), policy);
        assert_ne!(
            policy_for_size(0),
            policy,
            "tiny ciphertexts take more relative parity, not the default"
        );
    }

    #[test]
    fn small_ciphertexts_carry_proportionally_more_parity() {
        let tiny = policy_for_size(16);
        let small = policy_for_size(8 * 1024);
        let medium = policy_for_size(512 * 1024);
        assert!(tiny.space_amplification() > small.space_amplification());
        assert!(small.space_amplification() > medium.space_amplification());
        assert!(medium.space_amplification() > default_policy().space_amplification());
        assert!(tiny.max_tolerable_losses() * 2 > tiny.data_shards());
    }

    #[test]
    fn tables_are_consistent_and_monotone() {
        validate_tiers().expect("tier table");
        let sizes = [0, 1, 1024, 1025, 16 * 1024 + 1, 1024 * 1024, u64::MAX];
        let mut last = 0;
        for len in sizes {
            let policy = policy_for_size(len);
            assert!(policy.data_shards() >= 2);
            assert!(policy.parity_shards() >= 1);
            assert!(
                policy.data_shards() >= last,
                "data shards shrink with size at {len}"
            );
            last = policy.data_shards();
        }
    }
}
