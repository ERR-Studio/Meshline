// SPDX-License-Identifier: GPL-3.0-or-later
//! 已经受理并解开的一条消息。正文只在端侧存在，附件只是引用。

use meshline_core::{BlobId, DeviceId, IdentityId, MessageId};

use crate::conversation::{ConversationKind, ReceivedScope};

/// 一条已经受理并解开的消息。正文只在端侧存在。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ReceivedMessage {
    id: MessageId,
    sender: IdentityId,
    sender_device: DeviceId,
    kind: ConversationKind,
    scope: ReceivedScope,
    attachment: Option<BlobId>,
    body: Vec<u8>,
    hidden: bool,
}

impl ReceivedMessage {
    pub(crate) fn new(
        id: MessageId,
        sender: IdentityId,
        sender_device: DeviceId,
        kind: ConversationKind,
        scope: ReceivedScope,
        attachment: Option<BlobId>,
        body: Vec<u8>,
    ) -> Self {
        Self {
            id,
            sender,
            sender_device,
            kind,
            scope,
            attachment,
            body,
            hidden: false,
        }
    }

    /// 消息编号。
    #[must_use]
    pub const fn id(&self) -> MessageId {
        self.id
    }

    /// 发送方身份。
    #[must_use]
    pub const fn sender(&self) -> IdentityId {
        self.sender
    }

    /// 发送方设备。
    #[must_use]
    pub const fn sender_device(&self) -> DeviceId {
        self.sender_device
    }

    /// 会话种类。
    #[must_use]
    pub const fn kind(&self) -> ConversationKind {
        self.kind
    }

    /// 这条消息属于哪个会话：频道标识、群标识或直聊。
    #[must_use]
    pub const fn scope(&self) -> ReceivedScope {
        self.scope
    }

    /// 附件引用；需要正文时经 `BlobPort` 取回。
    #[must_use]
    pub const fn attachment(&self) -> Option<BlobId> {
        self.attachment
    }

    /// 正文。
    #[must_use]
    pub fn body(&self) -> &[u8] {
        &self.body
    }

    /// 本端是否还展示这条消息。软删除只改这个可见性。
    #[must_use]
    pub const fn is_hidden(&self) -> bool {
        self.hidden
    }

    pub(crate) const fn hide(&mut self) {
        self.hidden = true;
    }
}
