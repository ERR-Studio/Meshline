// SPDX-License-Identifier: GPL-3.0-or-later
//! 发送端台账：一条消息的状态、逐设备封好的报文、以及已经确认的设备。
//!
//! 「已投递」在群组与 Channel 场景下指消息已到达**全部**接收方设备，因此台账记着期望的
//! 设备集合与已确认的设备集合；只有两个集合相等时才推进到已投递。中间过程没有额外状态。

use std::collections::BTreeSet;

use meshline_core::{DeviceId, MessageId};

use crate::{
    error::MessageError,
    port::SealedBytes,
    state::{DeliveryConfirmation, LedgerCommit, MessageState},
};

/// 一段封好的外发报文：发给哪台设备、字节是什么。
#[derive(Clone, Debug)]
pub(crate) struct Frame {
    pub(crate) to: DeviceId,
    pub(crate) bytes: SealedBytes,
}

impl Frame {
    pub(crate) fn new(to: DeviceId, bytes: SealedBytes) -> Self {
        Self { to, bytes }
    }
}

/// 本端对一条已发消息的全部记录。
pub(crate) struct Outgoing {
    state: MessageState,
    frames: Vec<Frame>,
    expected: BTreeSet<DeviceId>,
    acknowledged: BTreeSet<DeviceId>,
    hidden: bool,
}

impl Outgoing {
    pub(crate) fn new(frames: Vec<Frame>) -> Self {
        let expected = frames.iter().map(|frame| frame.to).collect();
        Self {
            state: MessageState::LocalPendingChain,
            frames,
            expected,
            acknowledged: BTreeSet::new(),
            hidden: false,
        }
    }

    pub(crate) const fn state(&self) -> MessageState {
        self.state
    }

    pub(crate) fn frames(&self) -> &[Frame] {
        &self.frames
    }

    pub(crate) const fn hidden(&self) -> bool {
        self.hidden
    }

    pub(crate) const fn hide(&mut self) {
        self.hidden = true;
    }

    /// 事件一：账本给回了凭证。这是进入「已上链待投递」的唯一入口。
    pub(crate) fn chain_accepted(
        &mut self,
        commit: &LedgerCommit,
    ) -> Result<MessageState, MessageError> {
        let _ = commit.height();
        self.state = self.state.advance(crate::state::Milestone::ChainAccepted)?;
        Ok(self.state)
    }

    /// 事件二：某台接收设备确认到达。
    ///
    /// 返回 `Some(state)` 表示这条消息刚刚走到已投递；`None` 表示还有设备没确认。
    /// 全部确认之后的重复确认是幂等的，返回 `None`。
    pub(crate) fn receiver_confirmed(
        &mut self,
        id: &MessageId,
        confirmation: &DeliveryConfirmation,
    ) -> Result<Option<MessageState>, MessageError> {
        if confirmation.message() != *id {
            return Err(MessageError::UnknownMessage { id: *id });
        }
        let device = confirmation.device();
        if !self.expected.contains(&device) {
            return Err(MessageError::UnexpectedAcknowledger { id: *id, device });
        }
        if self.state == MessageState::Delivered {
            return Ok(None);
        }
        self.acknowledged.insert(device);
        if self.acknowledged != self.expected {
            return Ok(None);
        }
        self.state = self
            .state
            .advance(crate::state::Milestone::ReceiverConfirmed)?;
        Ok(Some(self.state))
    }
}
