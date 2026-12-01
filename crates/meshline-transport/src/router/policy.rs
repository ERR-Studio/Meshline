// SPDX-License-Identifier: GPL-3.0-or-later
//! 选路顺序：显式注入，不含内置默认（`C-LINK-4` 把链路切换策略留给 ADR）。

use crate::channel::ChannelKind;

/// 各通道种类的优先级顺序。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RoutePolicy {
    order: Vec<ChannelKind>,
}

impl RoutePolicy {
    /// 按给定顺序建立优先级；重复项只保留第一次出现的位置。
    #[must_use]
    pub fn new(order: impl IntoIterator<Item = ChannelKind>) -> Self {
        let mut unique = Vec::new();
        for kind in order {
            if !unique.contains(&kind) {
                unique.push(kind);
            }
        }
        Self { order: unique }
    }

    /// 优先级顺序。
    #[must_use]
    pub fn order(&self) -> &[ChannelKind] {
        &self.order
    }

    /// 某个通道在顺序中的位置；不在顺序里的通道不参与选路。
    #[must_use]
    pub fn rank(&self, kind: ChannelKind) -> Option<usize> {
        self.order.iter().position(|candidate| *candidate == kind)
    }
}
