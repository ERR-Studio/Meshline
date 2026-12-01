// SPDX-License-Identifier: GPL-3.0-or-later
//! Channel 的发送侧与订阅侧（规格「会话类型」：仅所有者发布，订阅者只收）。
//!
//! 两种句柄是两个类型，能力不同：
//!
//! - [`ChannelOutlet`] 是所有者侧的发布句柄，构造时要求交出所有者密钥，所以只有掌握它的一方
//!   拿得到；它实现 [`Outbound`]，因此是唯一能进入发送流程的 Channel 句柄。
//! - [`ChannelSubscription`] 是订阅者侧句柄，只有解密读的能力。它不实现 [`Outbound`]，
//!   也没有任何方法产出发送句柄或发布凭证：订阅者在类型上就没有发送路径（C-CONV-3）。

use meshline_core::IdentityId;
use meshline_crypto::{
    Channel, ChannelId, ChannelKey, ChannelPost, ChannelPublisher, Identity, IdentityPublic,
};

use crate::{
    conversation::{Conversation, ConversationKind, Publisher},
    error::MessageError,
};

use super::{Outbound, check_kind};

/// Channel 所有者侧的发布句柄。
///
/// 句柄借用所有者身份与频道，两者都不离开应用；频道本身不被句柄吞掉，所以同一个频道可以
/// 反复发布任意多条消息，每次发布由发布权柄现铸一张一次性凭证。
pub struct ChannelOutlet<'a> {
    conversation: Conversation,
    me: IdentityId,
    publisher: ChannelPublisher<'a>,
    subscribers: Vec<IdentityId>,
}

impl<'a> ChannelOutlet<'a> {
    /// 绑定频道与所有者密钥。
    ///
    /// # Errors
    ///
    /// 凭证与会话种类不符、会话不是 Channel，或交出的密钥不是该频道所有者时返回错误。
    pub fn new(
        conversation: Conversation,
        publisher: Publisher,
        channel: &'a Channel,
        owner: &'a Identity,
        subscribers: Vec<IdentityId>,
    ) -> Result<Self, MessageError> {
        check_kind(&conversation, &publisher)?;
        if conversation.kind() != ConversationKind::Channel {
            return Err(MessageError::WrongConversationKind {
                expected: ConversationKind::Channel,
                got: conversation.kind(),
            });
        }
        if conversation.owner() != Some(owner.id()) {
            return Err(MessageError::NotPermitted {
                actor: owner.id(),
                kind: conversation.kind(),
                action: crate::conversation::Permission::Publish,
            });
        }
        let authority =
            ChannelPublisher::new(channel, owner).map_err(|_| MessageError::NotPermitted {
                actor: owner.id(),
                kind: conversation.kind(),
                action: crate::conversation::Permission::Publish,
            })?;
        Ok(Self {
            conversation,
            me: owner.id(),
            publisher: authority,
            subscribers,
        })
    }

    /// 频道标识。
    #[must_use]
    pub const fn channel_id(&self) -> ChannelId {
        self.publisher.channel_id()
    }
}

impl Outbound for ChannelOutlet<'_> {
    fn conversation(&self) -> &Conversation {
        &self.conversation
    }

    fn publisher(&self) -> IdentityId {
        self.me
    }

    fn recipients(&self) -> Vec<IdentityId> {
        self.subscribers.clone()
    }

    fn devices(&self, book: &crate::port::DeviceBook) -> Vec<meshline_core::DeviceId> {
        self.subscribers
            .iter()
            .flat_map(|identity| book.device_ids_of(identity))
            .collect()
    }

    fn ciphertext(&mut self, payload: &[u8]) -> Result<Vec<u8>, MessageError> {
        let post = self.publisher.publish(payload)?;
        Ok(post.to_bytes()?)
    }
}

impl super::private::Sealed for ChannelOutlet<'_> {}

/// Channel 订阅者侧的句柄：只读。
///
/// 加成员、换密钥、发布消息都不在这里；它连 `Outbound` 都没有实现，所以传不进发送流程。
pub struct ChannelSubscription {
    conversation: Conversation,
    owner: IdentityPublic,
    channel: ChannelId,
    key: ChannelKey,
    epoch: u32,
}

impl ChannelSubscription {
    /// 由所有者签发的分发信封得到订阅句柄。
    ///
    /// # Errors
    ///
    /// 信封不是发给本设备的、签名不符或解封失败时返回错误。
    pub fn open(
        conversation: Conversation,
        owner: &IdentityPublic,
        grant: &meshline_crypto::ChannelGrant,
        device: &meshline_crypto::DeviceKeys,
    ) -> Result<Self, MessageError> {
        if conversation.kind() != ConversationKind::Channel {
            return Err(MessageError::WrongConversationKind {
                expected: ConversationKind::Channel,
                got: conversation.kind(),
            });
        }
        let key = grant.open(device, owner)?;
        Ok(Self {
            channel: grant.channel(),
            epoch: grant.epoch(),
            conversation,
            owner: *owner,
            key,
        })
    }

    /// 句柄所属的会话。
    #[must_use]
    pub const fn conversation(&self) -> &Conversation {
        &self.conversation
    }

    /// 频道标识。
    #[must_use]
    pub const fn channel_id(&self) -> ChannelId {
        self.channel
    }

    /// 当前纪元。
    #[must_use]
    pub const fn epoch(&self) -> u32 {
        self.epoch
    }

    /// 解开一条频道消息的正文。
    ///
    /// # Errors
    ///
    /// 所有者签名不符、密钥或纪元不符、密文被改动时返回错误。
    pub fn read(&self, post: &ChannelPost) -> Result<Vec<u8>, MessageError> {
        Ok(post.read(&self.owner, &self.key, self.epoch)?)
    }
}
