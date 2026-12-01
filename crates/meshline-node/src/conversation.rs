// SPDX-License-Identifier: GPL-3.0-or-later
//! 三种会话共用一个可解析的标识：`direct:<hex>` / `group:<hex>` / `channel:<hex>`。
//!
//! 会话标识出现在三处：历史日志的文件名、节点 API 的参数、界面上的 `conversationId`。三处用同一个
//! 文本形式，界面就不必自己拼前缀，也不需要知道群标识与频道标识是怎么派生的。
//!
//! 私聊的标识就是联系人身份的十六进制，与 P7 之前的外壳一致；裸十六进制仍然解析成私聊，所以旧
//! 的会话链接不会失效。

use std::fmt;

use meshline_core::IdentityId;
use meshline_crypto::{ChannelId, GroupId};
use meshline_message::ConversationKind;

use crate::error::NodeError;

/// 一个会话的标识：类型加上该类型的 32 字节标识。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum ConversationRef {
    /// 一对一会话：对端身份。
    Direct(IdentityId),
    /// 群组：群标识由群主公钥与群名派生。
    Group(GroupId),
    /// Channel。
    Channel(ChannelId),
}

impl ConversationRef {
    /// 会话类型。
    #[must_use]
    pub const fn kind(self) -> ConversationKind {
        match self {
            Self::Direct(_) => ConversationKind::Direct,
            Self::Group(_) => ConversationKind::Group,
            Self::Channel(_) => ConversationKind::Channel,
        }
    }

    /// 界面与节点 API 用的文本形式。
    #[must_use]
    pub fn to_text(self) -> String {
        let (prefix, bytes) = self.split();
        let mut text = String::with_capacity(prefix.len() + 1 + 64);
        text.push_str(prefix);
        text.push(':');
        text.push_str(&crate::hex::encode(&bytes));
        text
    }

    /// 历史日志的文件名主干：类型与字节拼成一段文件名安全的文本。
    #[must_use]
    pub fn key(self) -> String {
        let (prefix, bytes) = self.split();
        let mut text = String::with_capacity(prefix.len() + 1 + 64);
        text.push_str(prefix);
        text.push('-');
        text.push_str(&crate::hex::encode(&bytes));
        text
    }

    fn split(self) -> (&'static str, [u8; 32]) {
        match self {
            Self::Direct(identity) => ("direct", *identity.as_bytes()),
            Self::Group(group) => ("group", *group.as_bytes()),
            Self::Channel(channel) => ("channel", *channel.as_bytes()),
        }
    }

    /// 解析一个会话标识。裸十六进制按私聊处理。
    ///
    /// # Errors
    ///
    /// 前缀不是三种之一，或字节段不是 32 字节时返回 [`NodeError::Malformed`]。
    pub fn parse(text: &str) -> Result<Self, NodeError> {
        let (kind, hex) = match text.split_once(':') {
            Some((kind, hex)) => (kind, hex),
            None => ("direct", text),
        };
        let bytes = crate::hex::decode(hex)?;
        let bytes: [u8; 32] = bytes.try_into().map_err(|_| NodeError::Malformed {
            what: "a conversation id must carry exactly 32 bytes",
        })?;
        match kind {
            "direct" => Ok(Self::Direct(IdentityId::from_bytes(bytes))),
            "group" => Ok(Self::Group(GroupId::from_bytes(bytes))),
            "channel" => Ok(Self::Channel(ChannelId::from_bytes(bytes))),
            _ => Err(NodeError::Malformed {
                what: "a conversation id starts with direct, group or channel",
            }),
        }
    }
}

impl fmt::Display for ConversationRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_text())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_round_trips_through_its_text_form() {
        let identity = IdentityId::from_bytes([7; 32]);
        for conversation in [
            ConversationRef::Direct(identity),
            ConversationRef::Group(GroupId::from_bytes([9; 32])),
            ConversationRef::Channel(ChannelId::from_bytes([11; 32])),
        ] {
            let text = conversation.to_text();
            assert_eq!(ConversationRef::parse(&text).expect("parses"), conversation);
            assert_eq!(
                conversation.kind(),
                ConversationRef::parse(&text).expect("parses").kind()
            );
            assert_eq!(text, conversation.to_string());
        }
        // 裸十六进制仍然是私聊：旧会话链接不会失效。
        assert_eq!(
            ConversationRef::parse(&identity.to_string()).expect("parses"),
            ConversationRef::Direct(identity)
        );
    }

    #[test]
    fn a_malformed_id_is_refused() {
        assert!(ConversationRef::parse("group:nothex").is_err());
        assert!(ConversationRef::parse("group:00").is_err());
        assert!(ConversationRef::parse("thread:00").is_err());
    }
}
