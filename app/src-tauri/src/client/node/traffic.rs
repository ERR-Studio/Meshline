// SPDX-License-Identifier: GPL-3.0-or-later
//! 界面与节点之间的标识搬运：会话标识、身份标识、会话类型。
//!
//! 写错就是调用方写错了（`invalid-request`），不是「找不到」。三种会话共用一个可解析的文本形式，
//! 所以界面不需要自己拼前缀。

use meshline_core::IdentityId;
use meshline_node::conversation::ConversationRef;

use crate::client::errors::ClientApiError;

/// 会话标识的文本形式，与节点 API 用的是同一个。
pub(super) fn conversation_id(conversation: ConversationRef) -> String {
    conversation.to_text()
}

/// 界面给的会话标识 → 节点认的会话标识。写错就是调用方写错了，不是「找不到」。
pub(super) fn conversation_ref(text: &str) -> Result<ConversationRef, ClientApiError> {
    ConversationRef::parse(text).map_err(|error| {
        ClientApiError::invalid_request("conversation", format!("会话标识 {text}：{error}"))
    })
}

/// 界面给的成员身份标识 → 节点认的身份。
pub(super) fn identity(text: &str) -> Result<IdentityId, ClientApiError> {
    Ok(match conversation_ref(text)? {
        ConversationRef::Direct(identity) => identity,
        ConversationRef::Group(_) | ConversationRef::Channel(_) => {
            return Err(ClientApiError::invalid_request(
                "member",
                format!("{text} 是一个会话标识，不是身份标识"),
            ));
        }
    })
}
