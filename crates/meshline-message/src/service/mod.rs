// SPDX-License-Identifier: GPL-3.0-or-later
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

use meshline_core::{DeviceId, IdentityId, MessageId};
use meshline_crypto::{ChannelId, DeviceKeys, GroupId, IdentityPublic, SharedSecret};

use crate::{
    error::MessageError,
    inbox::{Inbox, ReceivedMessage},
    outbox::Outgoing,
    port::{BlobPort, DeviceBook, LedgerPort},
    state::MessageState,
};

pub use delivery::Delivery;
pub use receive::Received;

/// 一台对端设备的封装密钥：当前的一条，以及被它替换掉的那一条。
///
/// 留一代退路是刻意的：**一次握手不该让已经在路上的字节变得解不开。** 外层信封不带发送方，
/// 收件端靠「哪一对设备的封装密钥能解」认人；只留一条的话，重新握手会让还在路上的确认永远
/// 解不开，发送方那边就一直停在「已上链待投递」。这一代退路不参与发送：新报文一律用当前的密钥。
struct SealSlots {
    current: SharedSecret,
    previous: Option<SharedSecret>,
}

impl SealSlots {
    fn shift(&mut self, secret: SharedSecret) {
        self.previous = Some(std::mem::replace(&mut self.current, secret));
    }
}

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
    /// 每个群的当前成员名单。收件端据此拒绝已不在群里的人发来的消息——只靠发送端自觉是不够的：
    /// 被移出的一方可能手上有旧钥匙、旧会话，仍然封得出能被解开的密文。
    group_members: BTreeMap<GroupId, std::collections::BTreeSet<IdentityId>>,
    seals: BTreeMap<DeviceId, SealSlots>,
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
            group_members: BTreeMap::new(),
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

    /// 这台对端设备当前的封装密钥。发送方向只用它；上一代的只用于解开已经在路上的字节。
    pub(super) fn current_seal(&self, device: &DeviceId) -> Option<&SharedSecret> {
        self.seals.get(device).map(|slots| &slots.current)
    }

    /// 已经收到的消息。
    #[must_use]
    pub fn received(&self, id: &MessageId) -> Option<&ReceivedMessage> {
        self.inbox.received(id)
    }
}
