// SPDX-License-Identifier: GPL-3.0-or-later
//! 生命周期：账本提交与链路发送两个动作，以及只改本端可见性的软删除。

use std::collections::BTreeMap;

use meshline_core::{DeviceId, MessageId, NodeId};
use meshline_transport::Channel;

use super::MessageService;
use crate::{
    error::MessageError,
    port::{LedgerRecord, TombstoneRecord},
    state::{LedgerCommit, MessageState},
};

impl MessageService {
    /// 事件一：把封好的字节交给账本。账本接受后消息进入「已上链待投递」。
    ///
    /// # Errors
    ///
    /// 消息未知、当前不是「本地待上链」，或账本拒绝时返回错误；状态保持不变。
    pub fn commit(&mut self, id: &MessageId) -> Result<MessageState, MessageError> {
        // 先看状态再上链：重复提交不能真的再写一条记录（那是一次真实交易，也可能是一次真实费用）。
        let current = self
            .outbox
            .get(id)
            .ok_or(MessageError::UnknownMessage { id: *id })?
            .state();
        if current != MessageState::LocalPendingChain {
            return Err(MessageError::InvalidTransition {
                from: current,
                milestone: crate::state::Milestone::ChainAccepted,
            });
        }
        let outgoing = self
            .outbox
            .get_mut(id)
            .ok_or(MessageError::UnknownMessage { id: *id })?;
        let record = LedgerRecord::new(
            outgoing
                .frames()
                .iter()
                .map(|frame| frame.bytes.clone())
                .collect(),
        );
        let anchor = self.ledger.commit(&record)?;
        outgoing.chain_accepted(&LedgerCommit::new(anchor))
    }

    /// 把已上链的消息交给通道发出。
    ///
    /// 通道只看到封好的字节；寻址表由装配层给出，服务不认识任何链路实现。
    ///
    /// # Errors
    ///
    /// 消息未知、尚未上链、缺少端点或通道发送失败时返回错误。
    pub async fn dispatch(
        &self,
        id: &MessageId,
        channel: &dyn Channel,
        addresses: &BTreeMap<DeviceId, NodeId>,
    ) -> Result<usize, MessageError> {
        let outgoing = self
            .outbox
            .get(id)
            .ok_or(MessageError::UnknownMessage { id: *id })?;
        if outgoing.state() != MessageState::OnChainPendingDelivery {
            return Err(MessageError::NotReadyToDispatch {
                id: *id,
                state: outgoing.state(),
            });
        }
        let mut sent = 0;
        for frame in outgoing.frames() {
            let peer = addresses
                .get(&frame.to)
                .ok_or(MessageError::NoRouteToDevice { device: frame.to })?;
            channel.send(peer, frame.bytes.as_bytes()).await?;
            sent += 1;
        }
        Ok(sent)
    }

    /// 软删除：本端隐藏，并在链上留一条墓碑。
    ///
    /// 它不改状态、不发任何报文、不通知对端：没有撤回，没有远程擦除（C-MSG-4、B6）。
    ///
    /// # Errors
    ///
    /// 消息未知或账本拒绝墓碑时返回错误。
    pub fn soft_delete(&mut self, id: &MessageId) -> Result<(), MessageError> {
        if let Some(outgoing) = self.outbox.get_mut(id) {
            if !outgoing.hidden() {
                self.ledger.tombstone(&TombstoneRecord::for_message(id))?;
                outgoing.hide();
            }
            return Ok(());
        }
        let hidden = self
            .inbox
            .received(id)
            .ok_or(MessageError::UnknownMessage { id: *id })?
            .is_hidden();
        if !hidden {
            self.ledger.tombstone(&TombstoneRecord::for_message(id))?;
            self.inbox.hide(id);
        }
        Ok(())
    }
}
