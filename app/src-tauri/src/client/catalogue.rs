// SPDX-License-Identifier: GPL-3.0-or-later
//! 替身实现的只读样本：四个会话，覆盖三种会话类型、三种消息状态与一个空会话。
//!
//! 这些数据不是网络数据，也不是谁收发的消息：它们是 `StandInClientApi` 用来把界面结构摆出来的
//! 固定样本，界面顶部会一直标注来源。时间戳是常量，所以渲染结果与运行时刻无关。

use crate::client::types::{
    ConversationKind, ConversationView, MessageState, MessageView, SelfRole,
};

/// 一份带消息的私聊。
pub const DIRECT: &str = "conv-direct-riya";
/// 一个群组。
pub const GROUP: &str = "conv-group-chart";
/// 一个由他人所有、本端只是订阅者的 Channel。
pub const CHANNEL: &str = "conv-channel-notes";
/// 一个刚建立、还没有任何消息的私聊。
pub const EMPTY: &str = "conv-direct-kwan";

/// 会话列表。顺序即界面顺序。
#[must_use]
pub fn conversations() -> Vec<ConversationView> {
    vec![
        ConversationView {
            id: DIRECT.to_owned(),
            kind: ConversationKind::Direct,
            title: "riya".to_owned(),
            subtitle: "9f3a 4c21 7d05 e8b1".to_owned(),
            self_role: SelfRole::Member,
            last_message_at_ms: Some(1_796_106_945_000),
            locked: false,
        },
        ConversationView {
            id: GROUP.to_owned(),
            kind: ConversationKind::Group,
            title: "海图小组".to_owned(),
            subtitle: "5 位成员".to_owned(),
            self_role: SelfRole::Member,
            last_message_at_ms: Some(1_796_106_660_000),
            locked: false,
        },
        ConversationView {
            id: CHANNEL.to_owned(),
            kind: ConversationKind::Channel,
            title: "Meshline 公告".to_owned(),
            subtitle: "128 位订阅者".to_owned(),
            self_role: SelfRole::Subscriber,
            last_message_at_ms: Some(1_796_047_320_000),
            locked: false,
        },
        ConversationView {
            id: EMPTY.to_owned(),
            kind: ConversationKind::Direct,
            title: "kwan".to_owned(),
            subtitle: "1b7e 20cc 5a99 04f3".to_owned(),
            self_role: SelfRole::Member,
            last_message_at_ms: None,
            locked: false,
        },
    ]
}

/// 某个会话的消息；会话不存在时返回 `None`。
#[must_use]
pub fn messages(conversation_id: &str) -> Option<Vec<MessageView>> {
    let list = match conversation_id {
        DIRECT => vec![
            message(
                DIRECT,
                "m1",
                "riya",
                1_796_106_000_000,
                MessageState::Delivered,
                false,
                "短码换过公钥之后，这条路就不再经过任何目录。",
            ),
            message(
                DIRECT,
                "m2",
                "我",
                1_796_106_270_000,
                MessageState::Delivered,
                true,
                "收到。设备子密钥我这边也换好了。",
            ),
            message(
                DIRECT,
                "m3",
                "我",
                1_796_106_945_000,
                MessageState::LocalPendingChain,
                true,
                "这条还只在本机：账本没写入之前它一直是「本地待上链」。",
            ),
        ],
        GROUP => vec![
            message(
                GROUP,
                "m4",
                "riya",
                1_796_105_700_000,
                MessageState::Delivered,
                false,
                "群名我改成了「海图小组」，用的是群主密钥。",
            ),
            message(
                GROUP,
                "m5",
                "我",
                1_796_106_660_000,
                MessageState::OnChainPendingDelivery,
                true,
                "已上链，正在向其余四位成员的设备投递。",
            ),
        ],
        CHANNEL => vec![message(
            CHANNEL,
            "m6",
            "Meshline 公告",
            1_796_047_320_000,
            MessageState::Delivered,
            false,
            "Channel 只有所有者能发布。订阅者收得到，但拿不到回复入口。",
        )],
        EMPTY => Vec::new(),
        _ => return None,
    };
    Some(list)
}

fn message(
    conversation_id: &str,
    id: &str,
    sender: &str,
    sent_at_ms: u64,
    state: MessageState,
    from_self: bool,
    body: &str,
) -> MessageView {
    MessageView {
        id: id.to_owned(),
        conversation_id: conversation_id.to_owned(),
        sender_label: sender.to_owned(),
        sent_at_ms,
        state,
        from_self,
        body: body.to_owned(),
        seq: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_conversation_resolves_to_its_own_messages() {
        for conversation in conversations() {
            assert!(messages(&conversation.id).is_some(), "{}", conversation.id);
        }
        assert!(messages("conv-does-not-exist").is_none());
    }

    #[test]
    fn all_three_message_states_appear() {
        let states: Vec<MessageState> = [DIRECT, GROUP, CHANNEL]
            .iter()
            .filter_map(|id| messages(id))
            .flatten()
            .map(|message| message.state)
            .collect();
        for expected in [
            MessageState::LocalPendingChain,
            MessageState::OnChainPendingDelivery,
            MessageState::Delivered,
        ] {
            assert!(states.contains(&expected), "{expected:?}");
        }
    }

    #[test]
    fn the_empty_conversation_is_genuinely_empty() {
        let list = messages(EMPTY).unwrap_or_default();
        assert!(list.is_empty());
        let conversation = conversations().into_iter().find(|c| c.id == EMPTY);
        assert_eq!(conversation.and_then(|c| c.last_message_at_ms), None);
    }

    #[test]
    fn the_channel_sample_puts_the_local_identity_outside_membership() {
        let channel = conversations()
            .into_iter()
            .find(|c| c.id == CHANNEL)
            .expect("channel sample");
        assert_eq!(channel.kind, ConversationKind::Channel);
        assert_eq!(channel.self_role, SelfRole::Subscriber);
    }
}
