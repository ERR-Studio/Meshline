// SPDX-License-Identifier: GPL-3.0-or-later
//! 写入配额（ADR-0012 第 2 节）。
//!
//! 两类配额：每个 peer 每 24 小时最多写 200 条记录；`mailbox` 单独计 16 条/小时。配额按签发者
//! 计数，不按键计数——换键洗白自己要重新签发，签发者身份是这条记录唯一的开销。
//!
//! 这是本地准入规则，不是链上或全局规则：它保护的是**本端**的记录池与路由表，不假装阻止别人对
//! 全网灌水。

use std::collections::HashMap;

use crate::key::RecordKind;

/// 每个签发者 24 小时内的普通记录上限。
pub const WRITES_PER_DAY: u32 = 200;

/// 每个签发者 1 小时内的 `mailbox` 记录上限。
pub const MAILBOX_WRITES_PER_HOUR: u32 = 16;

/// 普通配额窗口：一天。
pub const DAY_WINDOW: u64 = 86_400;

/// 信箱配额窗口：一小时。
pub const HOUR_WINDOW: u64 = 3_600;

#[derive(Clone, Copy, Debug)]
struct Window {
    started_at: u64,
    used: u32,
}

/// 按签发者计数的本地写入配额。
#[derive(Default, Debug)]
pub struct Quota {
    windows: HashMap<([u8; 32], bool), Window>,
}

impl Quota {
    /// 空白额。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 申请一次写入。允许时记账并返回 `true`。
    pub fn admit(&mut self, signer: &[u8; 32], kind: RecordKind, now: u64) -> bool {
        let mailbox = kind == RecordKind::Mailbox;
        let (window_len, limit) = if mailbox {
            (HOUR_WINDOW, MAILBOX_WRITES_PER_HOUR)
        } else {
            (DAY_WINDOW, WRITES_PER_DAY)
        };
        let slot = self.windows.entry((*signer, mailbox)).or_insert(Window {
            started_at: now,
            used: 0,
        });
        if now.saturating_sub(slot.started_at) >= window_len {
            slot.started_at = now;
            slot.used = 0;
        }
        if slot.used >= limit {
            return false;
        }
        slot.used += 1;
        true
    }

    /// 某个签发者在当前窗口还剩多少条额度。
    #[must_use]
    pub fn remaining(&self, signer: &[u8; 32], kind: RecordKind) -> u32 {
        let (_, limit) = if kind == RecordKind::Mailbox {
            (HOUR_WINDOW, MAILBOX_WRITES_PER_HOUR)
        } else {
            (DAY_WINDOW, WRITES_PER_DAY)
        };
        let mailbox = kind == RecordKind::Mailbox;
        self.windows
            .get(&(*signer, mailbox))
            .map_or(limit, |window| limit.saturating_sub(window.used))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_day_quota_stops_the_201st_write() {
        let mut quota = Quota::new();
        let signer = [1u8; 32];
        for index in 0..WRITES_PER_DAY {
            assert!(quota.admit(&signer, RecordKind::Peer, 0), "write {index}");
        }
        assert!(!quota.admit(&signer, RecordKind::Peer, 0));
        assert_eq!(quota.remaining(&signer, RecordKind::Peer), 0);
    }

    #[test]
    fn the_window_rolls_over_and_refills_the_quota() {
        let mut quota = Quota::new();
        let signer = [2u8; 32];
        for _ in 0..WRITES_PER_DAY {
            assert!(quota.admit(&signer, RecordKind::Storage, 0));
        }
        assert!(quota.admit(&signer, RecordKind::Storage, DAY_WINDOW));
        assert_eq!(
            quota.remaining(&signer, RecordKind::Storage),
            WRITES_PER_DAY - 1
        );
    }

    #[test]
    fn mailbox_writes_have_their_own_tighter_budget() {
        let mut quota = Quota::new();
        let signer = [3u8; 32];
        for _ in 0..MAILBOX_WRITES_PER_HOUR {
            assert!(quota.admit(&signer, RecordKind::Mailbox, 0));
        }
        assert!(!quota.admit(&signer, RecordKind::Mailbox, 0));
        assert!(
            quota.admit(&signer, RecordKind::Peer, 0),
            "mailbox traffic does not consume the daily record budget"
        );
    }

    #[test]
    fn quotas_are_per_signer() {
        let mut quota = Quota::new();
        for _ in 0..WRITES_PER_DAY {
            assert!(quota.admit(&[4u8; 32], RecordKind::Relay, 0));
        }
        assert!(quota.admit(&[5u8; 32], RecordKind::Relay, 0));
    }
}
