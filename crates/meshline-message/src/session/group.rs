// SPDX-License-Identifier: GPL-3.0-or-later
//! 群组发送句柄（规格「群组聊天」：成员都能发，群管理由群主密钥授权）。
//!
//! 正文走 `meshline_crypto` 的 sender-key 链：每个发送者一条链，按纪元推进。群钥怎么送到
//! 成员手上仍是规格 §9 第 9 项的待决问题，本 crate 只消费已经建立好的链。

use meshline_core::IdentityId;
use meshline_crypto::SenderKey;

use crate::{
    conversation::{Conversation, ConversationKind, Publisher},
    error::MessageError,
};

use super::{Outbound, check_kind};

/// 群组里某个成员的发送侧。
pub struct GroupOutlet {
    conversation: Conversation,
    me: IdentityId,
    key: SenderKey,
    recipients: Vec<IdentityId>,
}

impl GroupOutlet {
    /// 绑定一条发送链与成员名单。
    ///
    /// `recipients` 是本端认定的群成员；发送句柄不加成员管理能力，增删成员只在
    /// [`crate::group::Group`] 里、由群主密钥授权。
    ///
    /// # Errors
    ///
    /// 凭证与会话种类不符，或会话不是群组时返回错误。
    pub fn new(
        conversation: Conversation,
        publisher: Publisher,
        key: SenderKey,
        recipients: Vec<IdentityId>,
    ) -> Result<Self, MessageError> {
        check_kind(&conversation, &publisher)?;
        if conversation.kind() != ConversationKind::Group {
            return Err(MessageError::WrongConversationKind {
                expected: ConversationKind::Group,
                got: conversation.kind(),
            });
        }
        Ok(Self {
            conversation,
            me: publisher.actor(),
            key,
            recipients,
        })
    }

    /// 取回这条发送链。调用方在发完之后还要接着用同一条链，所以句柄把链交还给它，而不是丢掉。
    #[must_use]
    pub fn into_key(self) -> SenderKey {
        self.key
    }

    /// 当前纪元。
    #[must_use]
    pub const fn epoch(&self) -> u32 {
        self.key.epoch()
    }
}

impl Outbound for GroupOutlet {
    fn conversation(&self) -> &Conversation {
        &self.conversation
    }

    fn publisher(&self) -> IdentityId {
        self.me
    }

    fn recipients(&self) -> Vec<IdentityId> {
        self.recipients.clone()
    }

    fn devices(&self, book: &crate::port::DeviceBook) -> Vec<meshline_core::DeviceId> {
        self.recipients
            .iter()
            .flat_map(|identity| book.device_ids_of(identity))
            .collect()
    }

    fn ciphertext(&mut self, payload: &[u8]) -> Result<Vec<u8>, MessageError> {
        Ok(self.key.seal(payload)?.to_bytes())
    }
}

impl super::private::Sealed for GroupOutlet {}
