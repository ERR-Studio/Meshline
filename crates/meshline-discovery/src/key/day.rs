// SPDX-License-Identifier: GPL-3.0-or-later
//! 天序号：`channel` 与 `inbox` 的键按天换桶的输入（ADR-0012 第 4 节）。
//!
//! 天以 UTC 零点为界。换桶之后，同一频道的查询在不同日子之间不可关联——代价是发布方每天要重发
//! 一次描述符。

/// 一天的秒数。
pub const DAY_SECONDS: u64 = 86_400;

/// 一个天序号，从 Unix 纪元起算。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Hash)]
pub struct DayBucket(u32);

impl DayBucket {
    /// 由 Unix 秒得到所属的那一天。
    #[must_use]
    pub fn from_unix_seconds(seconds: u64) -> Self {
        Self(u32::try_from(seconds / DAY_SECONDS).unwrap_or(u32::MAX))
    }

    /// 由原始天数构造。
    #[must_use]
    pub const fn from_index(index: u32) -> Self {
        Self(index)
    }

    /// 天序号。
    #[must_use]
    pub const fn index(self) -> u32 {
        self.0
    }

    /// 按天换桶的键用的是这 4 字节。
    #[must_use]
    pub const fn to_bytes(self) -> [u8; 4] {
        self.0.to_be_bytes()
    }
}
