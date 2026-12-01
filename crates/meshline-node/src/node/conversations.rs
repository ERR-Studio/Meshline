// SPDX-License-Identifier: GPL-3.0-or-later
//! 会话列表：本端知道的三种会话，一次列全。
//!
//! 三种会话来自三张不同的表——联系人（私聊）、群（群）、频道（自己建的与订阅的）——这里把它们
//! 合成一张，界面因此只需要一个列表，不需要知道背后有几张表。每一项都带上「本端是不是所有者」，
//! 界面据此决定显示哪些管理入口：不是所有者时那些控件**不存在**，不是灰掉的。

use meshline_core::IdentityId;
use meshline_message::ConversationKind;

use crate::conversation::ConversationRef;
use crate::node::Node;

/// 会话列表中的一项。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ConversationSummary {
    /// 会话标识。
    pub id: ConversationRef,
    /// 会话类型。
    pub kind: ConversationKind,
    /// 标题：私聊是联系人给的备注名，群是群名，自己建的频道是频道名；订阅的频道没有名字。
    pub title: Option<String>,
    /// 成员（群）或订阅者（自己建的频道）；私聊是双方，订阅的频道为空。
    pub members: Vec<IdentityId>,
    /// 群或频道的所有者；私聊没有。
    pub owner: Option<IdentityId>,
    /// 本端是不是这个群/频道的所有者。
    pub is_owner: bool,
    /// 最后一条可见消息的时间。
    pub last_message_at_ms: Option<u64>,
    /// 本端这次进程里有没有操作它的钥匙。只有 Channel 会为 `true`：历史读得到，收发不了，
    /// 界面据此显示「需要重新订阅」而不是把会话藏起来。
    pub locked: bool,
}

impl Node {
    /// 本端知道的全部会话。
    pub async fn conversations(&self) -> Vec<ConversationSummary> {
        let me = self.identity();
        let mut conversations = Vec::new();
        let contacts = self.contacts.lock().await.contacts().to_vec();
        for contact in contacts.iter().filter(|contact| contact.identity() != me) {
            let id = ConversationRef::Direct(contact.identity());
            conversations.push(ConversationSummary {
                id,
                kind: ConversationKind::Direct,
                title: Some(contact.name().to_owned()),
                members: vec![contact.identity(), me],
                owner: None,
                is_owner: false,
                last_message_at_ms: self.history_last_at(id),
                locked: false,
            });
        }
        for group in self.groups().await {
            let id = ConversationRef::Group(group.id);
            conversations.push(ConversationSummary {
                id,
                kind: ConversationKind::Group,
                title: Some(group.name),
                members: group.members,
                owner: Some(group.owner),
                is_owner: group.owner == me,
                last_message_at_ms: self.history_last_at(id),
                locked: false,
            });
        }
        let mut subscribed: Vec<IdentityId> = Vec::new();
        for channel in self.owned_channels().await {
            let id = ConversationRef::Channel(channel.id);
            conversations.push(ConversationSummary {
                id,
                kind: ConversationKind::Channel,
                title: channel.name,
                members: channel.subscribers.unwrap_or_default(),
                owner: Some(channel.owner),
                is_owner: true,
                last_message_at_ms: self.history_last_at(id),
                locked: channel.locked,
            });
        }
        for channel in self.subscribed_channels().await {
            subscribed.push(channel.owner);
            let id = ConversationRef::Channel(channel.id);
            conversations.push(ConversationSummary {
                id,
                kind: ConversationKind::Channel,
                title: channel.name,
                members: Vec::new(),
                owner: Some(channel.owner),
                is_owner: false,
                last_message_at_ms: self.history_last_at(id),
                locked: channel.locked,
            });
        }
        conversations
    }
}
