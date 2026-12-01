// SPDX-License-Identifier: GPL-3.0-or-later
//! 一个场景跑完之后的观测结果。

use std::time::Duration;

use super::{Attempt, Path, Route, Trigger};

/// 一个场景的结果。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Session {
    /// 最终路径；`None` 表示没连上。
    pub route: Option<Route>,
    /// 最后一次事件相对会话开始的时刻。
    pub elapsed: Duration,
    /// 按时间顺序的尝试记录。
    pub attempts: Vec<Attempt>,
    /// 让会话转入中继的触发原因。
    pub trigger: Option<Trigger>,
}

impl Session {
    /// 是否用到了中继。
    #[must_use]
    pub fn used_relay(&self) -> bool {
        self.attempts
            .iter()
            .any(|attempt| attempt.path == Path::Relay)
    }

    /// 直连尝试的次数。
    #[must_use]
    pub fn direct_attempts(&self) -> usize {
        self.attempts
            .iter()
            .filter(|attempt| attempt.path == Path::Direct)
            .count()
    }
}
