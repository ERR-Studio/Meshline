// SPDX-License-Identifier: GPL-3.0-or-later
//! 一次批量发送的结果，以及迁移记录。

use crate::channel::{ChannelKind, Receipt};

/// 一次为迁移而重发的记录。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Migration {
    /// 出故障的通道。
    pub from: ChannelKind,
    /// 接手在途帧的通道。
    pub to: ChannelKind,
    /// 迁移时仍在途、被重发的帧数。
    pub frames: usize,
}

/// 一次批量发送的结果。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Delivery {
    /// 最后一段帧使用的通道。
    pub channel: ChannelKind,
    /// 每一帧交给链路的回执。
    pub receipts: Vec<Receipt>,
    /// 本次发送中发生的迁移，按发生顺序。
    pub migrations: Vec<Migration>,
}

impl Delivery {
    /// 帧数。
    #[must_use]
    pub fn frames(&self) -> usize {
        self.receipts.len()
    }

    /// 是否发生过迁移。
    #[must_use]
    pub fn migrated(&self) -> bool {
        !self.migrations.is_empty()
    }
}
