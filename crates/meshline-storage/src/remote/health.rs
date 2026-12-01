// SPDX-License-Identifier: GPL-3.0-or-later
//! 对端的「刚失联」记录：一次判定之后，短时间内不再逐片重试。
//!
//! 一份对象有很多片，一个刚连着超时三次的节点，下一片不该再从零等三次——否则一次写入的耗时按
//! 片数线性增长，而真正失联的对端本该很快让读取路径放弃。冷却期取一个完整重试预算：期内不再
//! 打扰它，过一个预算之后照常再试，所以恢复也不需要人干预。

use std::time::{Duration, Instant};

use meshline_core::NodeId;

use super::client::RemoteShardStore;

impl RemoteShardStore {
    /// 冷却时长：一个完整重试预算。
    fn cooldown(&self) -> Duration {
        self.policy.budget()
    }

    /// 这根对端是否还在冷却期里。
    pub(super) fn is_down(&self, node: &NodeId) -> bool {
        let Ok(down) = self.down.lock() else {
            return false;
        };
        down.get(node)
            .is_some_and(|since| since.elapsed() < self.cooldown())
    }

    /// 记下一次不可达。
    pub(super) fn mark_down(&self, node: &NodeId) {
        if let Ok(mut down) = self.down.lock() {
            down.insert(*node, Instant::now());
        }
    }
}
