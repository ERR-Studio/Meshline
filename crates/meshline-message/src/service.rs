//! 消息服务（规格「3. 消息层」「消息状态机」）。
//!
//! 服务只做与消息直接相关的事：检查发布权限、把正文密文交给存储接缝、维护三态状态机、把密文
//! 交给通道发出、在软删除时上链留痕。它不实现分片存放，也不内置账本——两者分别是
//! `meshline-storage` 与 `meshline-incentive` 的职责，这里只通过 trait 调用。

use std::collections::BTreeMap;

use meshline_core::{BlobId, ContentStore, MessageId, NodeId};
use meshline_incentive::{ChainClient, TombstoneTarget};
use meshline_transport::Channel;

use crate::{Conversation, MessageError, MessageState, Milestone, Participant};

/// 本端对一条消息的全部记录。
#[derive(Clone, Copy, Debug)]
struct Tracked {
    state: MessageState,
    body: BlobId,
    hidden: bool,
}

/// 消息微服务。同一份实现同时服务私聊、群组与 Channel。
pub struct MessageService {
    store: Box<dyn ContentStore>,
    chain: Box<dyn ChainClient>,
    messages: BTreeMap<MessageId, Tracked>,
}

impl MessageService {
    /// 装配服务。两个依赖都由 `meshline-node` 注入。
    #[must_use]
    pub fn new(store: Box<dyn ContentStore>, chain: Box<dyn ChainClient>) -> Self {
        Self {
            store,
            chain,
            messages: BTreeMap::new(),
        }
    }

    /// 在发送端创建一条消息。
    ///
    /// `ciphertext` 必须是端侧已经加密好的正文（规格 §4、§6）；服务不接收明文。成功后消息停在
    /// 第一个状态：本地待上链。
    ///
    /// # Errors
    ///
    /// 该身份在这个会话里没有发布权，或正文存放失败时返回错误。
    pub fn create(
        &mut self,
        id: MessageId,
        conversation: &Conversation,
        actor: &Participant,
        ciphertext: &[u8],
    ) -> Result<MessageState, MessageError> {
        if !conversation.may_publish(actor) {
            return Err(MessageError::NotPermitted {
                actor: actor.identity,
                kind: conversation.kind,
            });
        }
        let body = self.store.put(ciphertext)?;
        let state = MessageState::LocalPendingChain;
        self.messages.insert(
            id,
            Tracked {
                state,
                body,
                hidden: false,
            },
        );
        Ok(state)
    }

    /// 账本接受了消息，推进到「已上链待投递」。
    ///
    /// # Errors
    ///
    /// 消息未知或状态不匹配时返回错误。
    pub fn confirm_chain(&mut self, id: &MessageId) -> Result<MessageState, MessageError> {
        self.advance(id, Milestone::ChainAccepted)
    }

    /// 接收方设备确认收到，推进到「已投递」。这不表示已读。
    ///
    /// # Errors
    ///
    /// 消息未知或尚未上链时返回错误。
    pub fn confirm_delivery(&mut self, id: &MessageId) -> Result<MessageState, MessageError> {
        self.advance(id, Milestone::ReceiverConfirmed)
    }

    /// 把已上链的消息交给通道发出。
    ///
    /// 正文从存储层取回密文后原样转交，服务本身不持有明文。
    ///
    /// # Errors
    ///
    /// 消息未知、尚未上链，或通道发送失败时返回错误。
    pub async fn dispatch(
        &self,
        channel: &dyn Channel,
        peer: &NodeId,
        id: &MessageId,
    ) -> Result<(), MessageError> {
        let tracked = self.lookup(id)?;
        if tracked.state != MessageState::OnChainPendingDelivery {
            return Err(MessageError::NotReadyToDispatch {
                id: *id,
                state: tracked.state,
            });
        }
        let ciphertext = self
            .store
            .get(&tracked.body)?
            .ok_or(MessageError::BodyMissing { id: *id })?;
        channel.send(peer, &ciphertext).await?;
        Ok(())
    }

    /// 软删除：本端隐藏该消息，并在链上留下标记。
    ///
    /// 不做服务端撤回，也不通知对端擦除副本；状态保持不变，因为撤回不改变发出事实。
    ///
    /// # Errors
    ///
    /// 消息未知或上链留痕失败时返回错误。
    pub fn soft_delete(&mut self, id: &MessageId) -> Result<(), MessageError> {
        self.lookup(id)?;
        self.chain.record_tombstone(TombstoneTarget::Message(*id))?;
        if let Some(entry) = self.messages.get_mut(id) {
            entry.hidden = true;
        }
        Ok(())
    }

    /// 本端是否还展示这条消息。
    ///
    /// # Errors
    ///
    /// 消息未知时返回错误。
    pub fn is_visible(&self, id: &MessageId) -> Result<bool, MessageError> {
        Ok(!self.lookup(id)?.hidden)
    }

    /// 当前状态。
    ///
    /// # Errors
    ///
    /// 消息未知时返回错误。
    pub fn state(&self, id: &MessageId) -> Result<MessageState, MessageError> {
        Ok(self.lookup(id)?.state)
    }

    fn advance(
        &mut self,
        id: &MessageId,
        milestone: Milestone,
    ) -> Result<MessageState, MessageError> {
        let tracked = self.lookup(id)?;
        let next = tracked.state.advance(milestone)?;
        if let Some(entry) = self.messages.get_mut(id) {
            entry.state = next;
        }
        Ok(next)
    }

    fn lookup(&self, id: &MessageId) -> Result<Tracked, MessageError> {
        self.messages
            .get(id)
            .copied()
            .ok_or(MessageError::UnknownMessage { id: *id })
    }
}
