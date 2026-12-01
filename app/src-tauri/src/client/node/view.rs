// SPDX-License-Identifier: GPL-3.0-or-later
//! 节点里的东西 → 界面要的形状。转换只在这里发生，别处不重复拼 DTO。
//!
//! 会话标识、成员显示名与三态状态各有唯一来源：标识与成员来自节点，显示名来自本端联系人簿，
//! 状态来自节点写进历史的那条记录。这里只做搬运，不做判断——判断都在节点里。

use std::collections::BTreeMap;

use meshline_core::IdentityId;
use meshline_message::MessageState as NodeState;
use meshline_node::ConversationSummary;
use meshline_node::contacts::Contact;
use meshline_node::history::{Direction, Entry};

use super::traffic::conversation_id;
use crate::client::types::{
    ContactView, ConversationDetail, ConversationKind, ConversationView, MemberView, MessageState,
    MessageView, SelfRole,
};

/// 一个线程内的显示名索引：身份 → 备注名。备注名缺失时退回身份指纹。
pub(super) struct Labels(BTreeMap<IdentityId, String>);

impl Labels {
    /// 由本端联系人簿建一张索引。
    pub(super) fn of(contacts: &[Contact]) -> Self {
        Self(
            contacts
                .iter()
                .map(|contact| (contact.identity(), contact.name().to_owned()))
                .collect(),
        )
    }

    /// 一个身份的显示名。
    pub(super) fn label(&self, identity: IdentityId) -> String {
        self.0
            .get(&identity)
            .cloned()
            .unwrap_or_else(|| meshline_crypto::Fingerprint::of(&identity).to_text())
    }
}

/// 节点的一个会话 → 列表里的一项。
pub(super) fn summary(
    summary: &ConversationSummary,
    labels: &Labels,
    me: IdentityId,
) -> ConversationView {
    ConversationView {
        id: conversation_id(summary.id),
        kind: kind(summary.kind),
        title: title(summary, labels),
        subtitle: subtitle_of(summary, me),
        self_role: role_of(summary.is_owner, summary.kind),
        last_message_at_ms: summary.last_message_at_ms,
        locked: summary.locked,
    }
}

/// 节点的一个会话 → 详情（成员、所有者、标题）。
pub(super) fn detail(
    summary: &ConversationSummary,
    labels: &Labels,
    me: IdentityId,
) -> ConversationDetail {
    ConversationDetail {
        id: conversation_id(summary.id),
        kind: kind(summary.kind),
        title: title(summary, labels),
        self_role: role_of(summary.is_owner, summary.kind),
        locked: summary.locked,
        owner: summary.owner.map(|owner| owner.to_string()),
        members: summary
            .members
            .iter()
            .map(|member| MemberView {
                id: member.to_string(),
                label: labels.label(*member),
                is_self: *member == me,
            })
            .collect(),
    }
}

/// 历史里的一条 → 界面上的气泡。
pub(super) fn entry(entry: &Entry, conversation: &str, labels: &Labels) -> MessageView {
    let from_self = entry.direction == Direction::Outbound;
    MessageView {
        id: entry.id.to_string(),
        conversation_id: conversation.to_owned(),
        sender_label: if from_self {
            "我".to_owned()
        } else {
            labels.label(entry.sender)
        },
        sent_at_ms: entry.sent_at_ms,
        state: state(entry.state),
        from_self,
        body: body_text(&entry.body),
        seq: Some(entry.seq),
    }
}

/// 一个联系人 → 界面上的联系人条目。
pub(super) fn contact(contact: &Contact) -> ContactView {
    ContactView {
        id: contact.identity().to_string(),
        label: contact.name().to_owned(),
        fingerprint: contact.offer.identity().fingerprint().to_text(),
    }
}

/// 节点的三态 → 界面的三态。两边是同一套状态，不做任何翻译或合并。
pub(super) const fn state(state: NodeState) -> MessageState {
    match state {
        NodeState::LocalPendingChain => MessageState::LocalPendingChain,
        NodeState::OnChainPendingDelivery => MessageState::OnChainPendingDelivery,
        NodeState::Delivered => MessageState::Delivered,
    }
}

/// 节点的会话类型 → 界面的会话类型。三种一一对应，没有第四种（C-CONV-1）。
pub(super) const fn kind(kind: meshline_message::ConversationKind) -> ConversationKind {
    match kind {
        meshline_message::ConversationKind::Direct => ConversationKind::Direct,
        meshline_message::ConversationKind::Group => ConversationKind::Group,
        meshline_message::ConversationKind::Channel => ConversationKind::Channel,
    }
}

fn title(summary: &ConversationSummary, labels: &Labels) -> String {
    summary
        .title
        .clone()
        .unwrap_or_else(|| match kind(summary.kind) {
            ConversationKind::Direct => summary
                .members
                .first()
                .map_or_else(|| "私聊".to_owned(), |peer| labels.label(*peer)),
            // 订阅的频道没有名字：显示标识前缀，而不是编一个名字。
            ConversationKind::Channel => {
                let id = conversation_id(summary.id);
                format!("Channel {}", id.chars().skip(8).take(8).collect::<String>())
            }
            ConversationKind::Group => "群组".to_owned(),
        })
}

fn subtitle_of(summary: &ConversationSummary, me: IdentityId) -> String {
    match kind(summary.kind) {
        // 私聊的副标题是对端的身份指纹：备注名可以重名，指纹才是线下核对过的那串。
        ConversationKind::Direct => summary
            .members
            .iter()
            .find(|member| **member != me)
            .map_or_else(
                || meshline_crypto::Fingerprint::of(&me).to_text(),
                |peer| meshline_crypto::Fingerprint::of(peer).to_text(),
            ),
        ConversationKind::Group => format!("{} 位成员", summary.members.len()),
        ConversationKind::Channel if summary.is_owner => {
            format!("{} 位订阅者", summary.members.len())
        }
        ConversationKind::Channel => "订阅的频道".to_owned(),
    }
}

fn role_of(is_owner: bool, kind: meshline_message::ConversationKind) -> SelfRole {
    if is_owner {
        return SelfRole::Owner;
    }
    if kind == meshline_message::ConversationKind::Channel {
        return SelfRole::Subscriber;
    }
    SelfRole::Member
}

/// 正文按 UTF-8 文本显示；不是文本时如实说清楚，不做有损解码假装它是字。
pub(super) fn body_text(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => format!("（这条正文不是 UTF-8 文本，{} 字节）", bytes.len()),
    }
}
