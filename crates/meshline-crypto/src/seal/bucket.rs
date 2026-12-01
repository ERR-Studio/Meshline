//! 定长桶与时间粗化：让密文长度与时间只透露「属于哪一档」。
//!
//! 长度按 [`BUCKETS`] 分档，超出的内容向上填零到下一档；因此同一档里的所有信封长度完全
//! 相同，转发节点从长度推不出正文大小。时间同理：只写时间桶序号，桶宽
//! [`TIMESTAMP_BUCKET_MS`]。

use crate::error::{CryptoError, Result};

/// 信封允许的固定总长度档位，单位字节。
pub const BUCKETS: [usize; 4] = [2048, 8192, 32_768, 131_072];

/// 时间戳粗化后的桶宽：5 分钟。
pub const TIMESTAMP_BUCKET_MS: u64 = 5 * 60 * 1000;

/// 选择容纳 `total` 字节的最小档位。
///
/// # Errors
///
/// 超过最大档位时返回 [`CryptoError::Malformed`]；调用方必须自己降级（例如只发摘要），
/// 不允许悄悄截断。
pub fn bucket_for(total: usize) -> Result<(usize, usize)> {
    for (class, size) in BUCKETS.iter().enumerate() {
        if total <= *size {
            return Ok((class, *size));
        }
    }
    Err(CryptoError::malformed(
        "sealed envelope exceeds the largest bucket",
    ))
}

/// 某个档位的总长度。
#[must_use]
pub fn bucket_size(class: usize) -> Option<usize> {
    BUCKETS.get(class).copied()
}

/// 把精确时间压成时间桶序号。
#[must_use]
pub const fn timestamp_bucket(timestamp_ms: u64) -> u32 {
    let bucket = timestamp_ms / TIMESTAMP_BUCKET_MS;
    if bucket > u32::MAX as u64 {
        u32::MAX
    } else {
        bucket as u32
    }
}

/// 把时间桶序号还原成桶的起点时刻。
#[must_use]
pub const fn bucket_start_ms(bucket: u32) -> u64 {
    (bucket as u64).saturating_mul(TIMESTAMP_BUCKET_MS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buckets_are_chosen_from_the_smallest_fitting_class() {
        assert_eq!(bucket_for(1).expect("fits"), (0, 2048));
        assert_eq!(bucket_for(2048).expect("fits"), (0, 2048));
        assert_eq!(bucket_for(2049).expect("fits"), (1, 8192));
        assert_eq!(bucket_for(131_072).expect("fits"), (3, 131_072));
        assert!(bucket_for(131_073).is_err());
        assert!(bucket_size(4).is_none());
    }

    #[test]
    fn timestamps_collapse_inside_a_five_minute_window() {
        let base = 1_700_000_100_000;
        assert_eq!(
            timestamp_bucket(base),
            timestamp_bucket(base + TIMESTAMP_BUCKET_MS - 1)
        );
        assert_ne!(
            timestamp_bucket(base),
            timestamp_bucket(base + TIMESTAMP_BUCKET_MS)
        );
        assert!(bucket_start_ms(timestamp_bucket(base)) <= base);
        assert_eq!(u64::from(timestamp_bucket(u64::MAX)), u64::from(u32::MAX));
    }
}
