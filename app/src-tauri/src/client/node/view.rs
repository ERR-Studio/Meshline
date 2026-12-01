//! 节点里的东西 → 界面要的形状。转换只在这里发生，别处不重复拼 DTO。

use meshline_core::IdentityId;
use meshline_message::MessageState as NodeState;
use meshline_node::contacts::Contact;

use crate::client::errors::ClientApiError;
use crate::client::types::{
    ContactView, ConversationKind, ConversationView, MessageState, SelfRole,
};

/// 会话标识就是联系人身份的十六进制：对端设备看到的是同一个值。
pub(super) fn conversation_id(identity: IdentityId) -> String {
    identity.to_string()
}

/// 把界面给的会话标识换回对端身份。不合法就是调用方写错了，不是「找不到」。
pub(super) fn peer(conversation_id: &str) -> Result<IdentityId, ClientApiError> {
    let bytes = meshline_node::hex::decode(conversation_id).map_err(|_| {
        ClientApiError::invalid_request(
            "messages",
            format!("会话标识 {conversation_id} 不是十六进制身份标识"),
        )
    })?;
    let bytes: [u8; IdentityId::LEN] = bytes.try_into().map_err(|_| {
        ClientApiError::invalid_request(
            "messages",
            format!(
                "会话标识 {conversation_id} 不是 {} 字节的身份标识",
                IdentityId::LEN
            ),
        )
    })?;
    Ok(IdentityId::from_bytes(bytes))
}

/// 一个联系人 → 一个私聊会话。群组与 Channel 的会话表还不存在，所以这里只有私聊。
pub(super) fn conversation(contact: &Contact, last_at: Option<u64>) -> ConversationView {
    ConversationView {
        id: conversation_id(contact.identity()),
        kind: ConversationKind::Direct,
        title: contact.name().to_owned(),
        subtitle: contact.offer.identity().fingerprint().to_text(),
        self_role: SelfRole::Member,
        last_message_at_ms: last_at,
    }
}

/// 一个联系人 → 界面上的联系人条目。
pub(super) fn contact(contact: &Contact) -> ContactView {
    ContactView {
        id: conversation_id(contact.identity()),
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
