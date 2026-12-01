//! 消息服务（规格「3. 消息层」「消息状态机」）。
//!
//! 服务只做与消息直接相关的事：把正文加密、把信封与正文封成定长桶、维护三态状态机、通过
//! 通道收发、软删除时上链留痕。它不分片、不记账、不查询账本——那是存储服务与链客户端的事，
//! 这里只经 [`LedgerPort`] 与 [`BlobPort`] 两个接缝调用。
//!
//! 状态推进只有两个入口：[`MessageService::commit`]（账本事件）与
//! [`MessageService::receive`] 收到的投递确认（接收方事件）。没有第三个入口可以改状态。

mod body;
mod delivery;
mod install;
mod lifecycle;
mod receive;
mod send;

use std::collections::BTreeMap;

use meshline_core::{DeviceId, MessageId};
use meshline_crypto::{ChannelId, DeviceKeys, IdentityPublic, SharedSecret};

use crate::{
    error::MessageError,
    inbox::{Inbox, ReceivedMessage},
    outbox::Outgoing,
    port::{BlobPort, DeviceBook, LedgerPort},
    state::MessageState,
};

pub use delivery::Delivery;
pub use receive::Received;

/// 消息微服务。私聊、群组与 Channel 共用这一份实现。
pub struct MessageService {
    identity: IdentityPublic,
    device: DeviceKeys,
    ledger: Box<dyn LedgerPort>,
    blobs: Box<dyn BlobPort>,
    book: DeviceBook,
    outbox: BTreeMap<MessageId, Outgoing>,
    inbox: Inbox,
    channel_owners: BTreeMap<ChannelId, IdentityPublic>,
    seals: BTreeMap<DeviceId, SharedSecret>,
}

impl MessageService {
    /// 装配服务。账本与存储接缝由 `meshline-node` 注入。
    #[must_use]
    pub fn new(
        identity: IdentityPublic,
        device: DeviceKeys,
        ledger: Box<dyn LedgerPort>,
        blobs: Box<dyn BlobPort>,
    ) -> Self {
        Self {
            identity,
            device,
            ledger,
            blobs,
            book: DeviceBook::new(),
            outbox: BTreeMap::new(),
            inbox: Inbox::default(),
            channel_owners: BTreeMap::new(),
            seals: BTreeMap::new(),
        }
    }

    /// 本端身份。
    #[must_use]
    pub const fn identity(&self) -> &IdentityPublic {
        &self.identity
    }

    /// 本端设备标识。
    #[must_use]
    pub fn device_id(&self) -> DeviceId {
        self.device.id()
    }

    /// 已发消息的当前状态。
    ///
    /// # Errors
    ///
    /// 本端没有发出过这条消息时返回 [`MessageError::UnknownMessage`]。
    pub fn state(&self, id: &MessageId) -> Result<MessageState, MessageError> {
        self.outbox
            .get(id)
            .map(Outgoing::state)
            .ok_or(MessageError::UnknownMessage { id: *id })
    }

    /// 本端是否还展示这条消息（发出或收到都算）。
    ///
    /// # Errors
    ///
    /// 本端没有这条消息的痕迹时返回 [`MessageError::UnknownMessage`]。
    pub fn is_visible(&self, id: &MessageId) -> Result<bool, MessageError> {
        if let Some(outgoing) = self.outbox.get(id) {
            return Ok(!outgoing.hidden());
        }
        if let Some(received) = self.inbox.received(id) {
            return Ok(!received.is_hidden());
        }
        Err(MessageError::UnknownMessage { id: *id })
    }

    /// 已经收到的消息。
    #[must_use]
    pub fn received(&self, id: &MessageId) -> Option<&ReceivedMessage> {
        self.inbox.received(id)
    }
}
