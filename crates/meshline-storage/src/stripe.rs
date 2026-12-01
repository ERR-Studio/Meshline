// SPDX-License-Identifier: GPL-3.0-or-later
//! 条带划分（ADR-0005 §1）。
//!
//! 单组 Reed-Solomon 的数据容量是 `k × shard_size`，而 `shard_size` 自己被 16 MiB 的天花板卡住，
//! 所以大对象必须切成若干条带、逐条编码：`stripe_count = ceil(len / (k × 16 MiB))`，至少 1。
//! 条带数写进清单——重建时靠它判断一片属于哪一条，缺了就无法重建。
//!
//! 公式是 ADR 写死的，这里只实现它：单片大小 `clamp(ceil(len / (k × stripe_count)), 64 KiB, 16 MiB)`。

use crate::{ErasurePolicy, StorageError};

/// 单片上限：ADR-0005 的 16 MiB。
pub const MAX_SHARD_BYTES: usize = 16 * 1024 * 1024;

/// 单片下限：ADR-0005 的 64 KiB。小对象靠档位的 m/k 比值换可靠性，单片不再继续缩小。
pub const MIN_SHARD_BYTES: usize = 64 * 1024;

/// 一次写入的条带划分。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct StripePlan {
    /// 条带数，按 ADR 的公式算出，至少 1。
    pub count: u16,
    /// 每条条带里每个分片的字节数（最后一条也补齐到同样大小）。
    pub shard_size: usize,
}

impl StripePlan {
    /// 一条条带能装下的明文字节数。
    #[must_use]
    pub fn capacity(&self, policy: ErasurePolicy) -> usize {
        usize::from(policy.data_shards()) * self.shard_size
    }
}

/// 按 ADR-0005 的公式算出条带数与单片大小。
///
/// # Errors
///
/// 对象大到需要超过 65535 条条带时返回错误：条带号是 `u16`，与其悄悄截断，不如拒绝。
pub fn plan(ciphertext_len: u64, policy: ErasurePolicy) -> Result<StripePlan, StorageError> {
    plan_with_limit(ciphertext_len, policy, MAX_SHARD_BYTES)
}

/// 与 [`plan`] 相同，但显式给出单片上限。
///
/// 生产路径固定用 [`MAX_SHARD_BYTES`]；测试用它把条带切小，好在几兆内跑到「多条条带」的分支。
///
/// # Errors
///
/// 对象大到需要超过 65535 条条带时返回错误。
pub fn plan_with_limit(
    ciphertext_len: u64,
    policy: ErasurePolicy,
    max_shard_bytes: usize,
) -> Result<StripePlan, StorageError> {
    let data = u64::from(policy.data_shards());
    let max_shard = max_shard_bytes as u64;
    let count = ciphertext_len.div_ceil(data * max_shard).max(1);
    let count = u16::try_from(count).map_err(|_| StorageError::InvalidPolicy {
        reason: "object needs more stripes than a 16-bit stripe index allows",
    })?;

    let per_stripe = ciphertext_len.div_ceil(data * u64::from(count)).max(1);
    let floor = (MIN_SHARD_BYTES as u64).min(max_shard);
    // 编码库要求分片长度是 2 的倍数；1 MiB 配 6 数据块就会算出 174763 这种奇数长度，
    // 直接交给它会被整组拒绝。向上取偶，再压回上限。
    let ceiling = max_shard - max_shard % 2;
    let shard_size = per_stripe
        .clamp(floor, max_shard)
        .next_multiple_of(2)
        .min(ceiling.max(2)) as usize;

    Ok(StripePlan { count, shard_size })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(data: u16, parity: u16) -> ErasurePolicy {
        ErasurePolicy::new(data, parity).expect("policy")
    }

    #[test]
    fn small_objects_fit_in_one_stripe_at_the_floor() {
        let plan = plan(1, policy(4, 3)).expect("plan");
        assert_eq!(plan.count, 1);
        assert_eq!(plan.shard_size, MIN_SHARD_BYTES);
    }

    #[test]
    fn the_shard_size_never_exceeds_the_adr_ceiling() {
        // k=4 时一组的上限是 4 × 16 MiB = 64 MiB。
        let just_under = plan(64 * 1024 * 1024 - 1, policy(4, 3)).expect("plan");
        assert_eq!(just_under.count, 1);
        assert_eq!(just_under.shard_size, MAX_SHARD_BYTES);

        let at_limit = plan(64 * 1024 * 1024, policy(4, 3)).expect("plan");
        assert_eq!(at_limit.count, 1);
        assert_eq!(at_limit.shard_size, MAX_SHARD_BYTES);
    }

    #[test]
    fn one_byte_over_the_limit_needs_two_stripes() {
        let plan = plan(64 * 1024 * 1024 + 1, policy(4, 3)).expect("plan");
        assert_eq!(plan.count, 2);
        assert!(plan.shard_size < MAX_SHARD_BYTES);
        assert!(plan.capacity(policy(4, 3)) * 2 > 64 * 1024 * 1024);
    }

    #[test]
    fn many_stripes_keep_the_formula() {
        let size = 8 * 1024 * 1024 * 1024_u64;
        let p = policy(32, 9);
        let plan = plan(size, p).expect("plan");
        // 一组的上限是 k × 16 MiB = 512 MiB，8 GiB 正好 16 组。
        assert_eq!(plan.count, 16);
        assert_eq!(plan.shard_size, MAX_SHARD_BYTES);
        assert!(plan.capacity(p) as u64 * u64::from(plan.count) >= size);
    }

    #[test]
    fn a_reduced_limit_splits_a_small_object_into_several_stripes() {
        let limit = 4096;
        let bytes = (4 * limit * 3 + 7) as u64;
        let plan = plan_with_limit(bytes, policy(4, 3), limit).expect("plan");
        assert_eq!(plan.count, 4);
        // 上限 4 KiB 低于 ADR 的 64 KiB 下限，此时下限跟着上限走。
        assert_eq!(plan.shard_size, limit);
        assert!(plan.capacity(policy(4, 3)) * usize::from(plan.count) >= bytes as usize);
    }

    #[test]
    fn planned_shard_sizes_are_always_even() {
        let p = policy(6, 3);
        // 1 MiB / 6 = 174763（奇数），必须被抬成偶数再交给编码库。
        let planned = plan(1024 * 1024, p).expect("plan");
        assert_eq!(planned.shard_size % 2, 0);
        assert!(planned.shard_size >= (1024 * 1024_usize).div_ceil(6));

        for len in [1u64, 3, 7, 1023, 1024 * 1024, 1024 * 1024 - 1] {
            for (k, m) in [(4u16, 3u16), (6, 3), (10, 4), (32, 9)] {
                let planned = plan(len, policy(k, m)).expect("plan");
                assert_eq!(planned.shard_size % 2, 0, "len {len} k {k}");
                assert!(planned.shard_size <= MAX_SHARD_BYTES);
            }
        }
    }

    #[test]
    fn absurd_lengths_are_rejected_rather_than_truncated() {
        assert!(plan(u64::MAX, policy(4, 3)).is_err());
    }
}
