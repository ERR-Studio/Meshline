// SPDX-License-Identifier: GPL-3.0-or-later
//! 传输扰动策略：丢包、重复、乱序。

/// 传输扰动策略。`0` 表示关闭对应的扰动。
#[derive(Clone, Copy, Debug)]
pub struct Policy {
    /// 每第 N 条报文丢掉。
    pub drop_every: usize,
    /// 每第 N 条报文重复一次。
    pub duplicate_every: usize,
    /// 把报文插到队列的随机位置（乱序）。
    pub reorder: bool,
}

impl Policy {
    /// 不扰动。
    #[must_use]
    pub const fn perfect() -> Self {
        Self {
            drop_every: 0,
            duplicate_every: 0,
            reorder: false,
        }
    }

    /// 丢包。
    #[must_use]
    pub const fn dropping(every: usize) -> Self {
        Self {
            drop_every: every,
            duplicate_every: 0,
            reorder: false,
        }
    }

    /// 重复。
    #[must_use]
    pub const fn duplicating(every: usize) -> Self {
        Self {
            drop_every: 0,
            duplicate_every: every,
            reorder: false,
        }
    }

    /// 乱序。
    #[must_use]
    pub const fn reordering() -> Self {
        Self {
            drop_every: 0,
            duplicate_every: 0,
            reorder: true,
        }
    }
}
