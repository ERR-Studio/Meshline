// SPDX-License-Identifier: GPL-3.0-or-later
//! 端侧时间与粗化。
//!
//! 密码学记录需要「现在」：授权有效期、吊销时间、粗化时间戳都按它判断。这里只提供两种
//! 读数——精确的 Unix 毫秒（端侧内部用）与粗化后的时间桶（会离开端侧的东西用）。

/// 当前 Unix 毫秒。
///
/// 系统时钟早于纪元时返回 0，而不是 panic；端侧时间一旦异常，授权校验会因「未过期」放宽
/// 而不是误判为过期。
#[cfg(feature = "std")]
#[must_use]
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
}

/// 把精确时间压成时间桶序号。
#[must_use]
pub const fn coarsen(timestamp_ms: u64, bucket_ms: u64) -> u64 {
    if bucket_ms == 0 {
        return 0;
    }
    timestamp_ms / bucket_ms
}

/// 把时间桶序号还原成桶的起点时刻。
#[must_use]
pub const fn uncoarsen(bucket: u64, bucket_ms: u64) -> u64 {
    bucket.saturating_mul(bucket_ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coarsening_hides_everything_inside_a_bucket() {
        let bucket = 300_000;
        let base = 1_700_000_100_000;
        assert_eq!(coarsen(base, bucket), coarsen(base + 299_999, bucket));
        assert_ne!(coarsen(base, bucket), coarsen(base + 300_000, bucket));
        assert_eq!(
            uncoarsen(coarsen(1_700_000_123_456, bucket), bucket),
            1_700_000_100_000
        );
    }

    #[test]
    fn zero_bucket_does_not_divide_by_zero() {
        assert_eq!(coarsen(42, 0), 0);
    }

    #[cfg(feature = "std")]
    #[test]
    fn clock_is_after_the_epoch() {
        assert!(now_ms() > 1_600_000_000_000);
    }
}
