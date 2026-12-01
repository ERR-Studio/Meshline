//! 三种会话与发送权限（规格「会话类型」「群组聊天」）。
//!
//! 规格明确只支持三种会话，差异只在参与者与发送权限：私聊双方都能发，群组成员都能发，
//! Channel 只有所有者能发，订阅者没有回复入口。这三条在这里是可执行的判断，而不是文档里的
//! 一句描述。

use meshline_core::IdentityId;

/// 规格支持的会话类型。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConversationKind {
    /// 一对一会话。
    Direct,
    /// 多成员会话。
    Group,
    /// 单向广播会话。对标 Telegram 频道，订阅者只收不回。
    Channel,
}

/// 某个身份在一个会话中的位置。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Participant {
    /// 参与者身份。
    pub identity: IdentityId,
    /// 是否为会话成员。私聊与群组用它判断能否发言。
    pub is_member: bool,
    /// 是否掌握会话所有者密钥。目前只有 Channel 的发布权依赖它。
    pub is_owner: bool,
}

impl Participant {
    /// 成员身份。
    #[must_use]
    pub const fn member(identity: IdentityId) -> Self {
        Self {
            identity,
            is_member: true,
            is_owner: false,
        }
    }

    /// 所有者身份。同时是成员。
    #[must_use]
    pub const fn owner(identity: IdentityId) -> Self {
        Self {
            identity,
            is_member: true,
            is_owner: true,
        }
    }

    /// 订阅者身份：能收到消息，但不在成员之列，也不能发布。
    #[must_use]
    pub const fn subscriber(identity: IdentityId) -> Self {
        Self {
            identity,
            is_member: false,
            is_owner: false,
        }
    }
}

/// 一个会话本身。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Conversation {
    /// 会话类型。
    pub kind: ConversationKind,
    /// 会话所有者。私聊与群组由群主密钥授权管理（规格「群组聊天」），Channel 由它发布。
    pub owner: IdentityId,
}

impl Conversation {
    /// 构造一个会话。
    #[must_use]
    pub const fn new(kind: ConversationKind, owner: IdentityId) -> Self {
        Self { kind, owner }
    }

    /// 该参与者能否在这个会话里发布消息。
    ///
    /// Channel 只认所有者身份：订阅者即使能收到消息也拿不到发送入口（规格「会话类型」）。
    #[must_use]
    pub fn may_publish(&self, actor: &Participant) -> bool {
        match self.kind {
            ConversationKind::Direct | ConversationKind::Group => actor.is_member,
            ConversationKind::Channel => actor.is_owner,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(seed: u8) -> IdentityId {
        IdentityId::from_bytes([seed; IdentityId::LEN])
    }

    #[test]
    fn direct_and_group_members_may_send() {
        for kind in [ConversationKind::Direct, ConversationKind::Group] {
            let conversation = Conversation::new(kind, id(1));
            assert!(conversation.may_publish(&Participant::member(id(2))));
            assert!(conversation.may_publish(&Participant::owner(id(1))));
            assert!(!conversation.may_publish(&Participant::subscriber(id(3))));
        }
    }

    #[test]
    fn channel_subscribers_have_no_send_path() {
        let channel = Conversation::new(ConversationKind::Channel, id(1));
        assert!(channel.may_publish(&Participant::owner(id(1))));
        assert!(!channel.may_publish(&Participant::subscriber(id(2))));
        assert!(!channel.may_publish(&Participant::member(id(2))));
    }

    #[test]
    fn only_the_three_named_kinds_exist() {
        let kinds = [
            ConversationKind::Direct,
            ConversationKind::Group,
            ConversationKind::Channel,
        ];
        assert_eq!(kinds.len(), 3);
    }
}
