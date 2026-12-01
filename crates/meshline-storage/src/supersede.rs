// SPDX-License-Identifier: GPL-3.0-or-later
//! 被取代清单的保留窗口（ADR-0005）。

use crate::{manifest::ObjectManifest, migration::SUPERSEDE_GRACE_MS};

/// 一份已经被取代的清单，连同它可以被回收的时刻。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SupersededManifest {
    /// 被取代的清单。
    pub manifest: ObjectManifest,
    /// 取代发生的时刻，毫秒。
    pub superseded_at_ms: u64,
}

impl SupersededManifest {
    /// 这份旧集合最早可以被回收的时刻。
    #[must_use]
    pub fn collectible_at_ms(&self) -> u64 {
        self.superseded_at_ms.saturating_add(SUPERSEDE_GRACE_MS)
    }

    /// 到了 `now_ms` 是否已过宽限期，可以回收。
    #[must_use]
    pub fn is_collectible(&self, now_ms: u64) -> bool {
        now_ms >= self.collectible_at_ms()
    }
}
