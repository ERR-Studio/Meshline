// SPDX-License-Identifier: GPL-3.0-or-later
//! 定长桶与时间粗化：让密文长度与时间只透露「属于哪一档」。
//!
//! 档位与时间精度按 ADR-0009 §2、§3：**8 个尺寸档**——1 / 4 / 16 / 64 / 256 / 1024 / 4096 KiB，
//! 第 8 档是「超出即分片」，这类内容不再当消息封，改走文件存储路径（ADR-0005）。外层时间精度
//! 是**1 小时桶**。
//!
//! 填充字节由 CSPRNG 生成，不是零：全零填充能被压缩或模式分析还原出真实长度。

use crate::error::{CryptoError, Result};

/// 消息信封的固定长度档位，单位字节（ADR-0009 §2）。
pub const BUCKETS: [usize; 7] = [
    1024,
    4096,
    16_384,
    65_536,
    262_144,
    1024 * 1024,
    4096 * 1024,
];

/// 档位总数：七个固定档 + 第 8 档「超出即分片」。
pub const BUCKET_CLASSES: usize = BUCKETS.len() + 1;

/// 时间戳粗化后的桶宽：1 小时（ADR-0009 §3）。
pub const TIMESTAMP_BUCKET_MS: u64 = 60 * 60 * 1000;

/// 选择容纳 `total` 字节的最小档位。
///
/// # Errors
///
/// 超过 4096 KiB 时返回 [`CryptoError::Malformed`]：那是第 8 档，调用方必须改走文件存储路径，
/// 不允许悄悄截断，也不允许伪造一个更大的档位。
pub fn bucket_for(total: usize) -> Result<(usize, usize)> {
    for (class, size) in BUCKETS.iter().enumerate() {
        if total <= *size {
            return Ok((class, *size));
        }
    }
    Err(CryptoError::malformed(
        "sealed envelope exceeds the largest burst bucket",
    ))
}

/// 某个档位的总长度；越界返回 `None`。
#[must_use]
pub fn bucket_size(class: usize) -> Option<usize> {
    BUCKETS.get(class).copied()
}

/// 该长度是否必须走文件存储路径（ADR-0009 第 8 档）。
#[must_use]
pub fn spills_to_storage(total: usize) -> bool {
    total > BUCKETS[BUCKETS.len() - 1]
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
        assert_eq!(bucket_for(1).expect("fits"), (0, 1024));
        assert_eq!(bucket_for(1024).expect("fits"), (0, 1024));
        assert_eq!(bucket_for(1025).expect("fits"), (1, 4096));
        assert_eq!(bucket_for(4096 * 1024).expect("fits"), (6, 4096 * 1024));
        assert!(bucket_for(4096 * 1024 + 1).is_err());
        assert!(bucket_size(7).is_none());
        assert!(spills_to_storage(4096 * 1024 + 1));
        assert!(!spills_to_storage(4096 * 1024));
    }

    #[test]
    fn there_are_eight_classes() {
        assert_eq!(BUCKET_CLASSES, 8);
        assert_eq!(BUCKETS.len() + 1, BUCKET_CLASSES);
    }

    #[test]
    fn timestamps_collapse_inside_a_one_hour_window() {
        let base = 1_700_000_000_000;
        let aligned = base / TIMESTAMP_BUCKET_MS * TIMESTAMP_BUCKET_MS;
        assert_eq!(
            timestamp_bucket(aligned),
            timestamp_bucket(aligned + TIMESTAMP_BUCKET_MS - 1)
        );
        assert_ne!(
            timestamp_bucket(aligned),
            timestamp_bucket(aligned + TIMESTAMP_BUCKET_MS)
        );
        assert!(bucket_start_ms(timestamp_bucket(base)) <= base);
        assert_eq!(u64::from(timestamp_bucket(u64::MAX)), u64::from(u32::MAX));
    }
}
