// SPDX-License-Identifier: GPL-3.0-or-later
//! 节点之间的一帧：用途头加在服务交上来的字节外面。
//!
//! 通道外衣（请求与回执两个方向）在 [`ports`]。

mod ports;

pub use ports::{MessagePort, ReplyPort, ShardPort};

use meshline_transport::{ChannelError, ChannelKind};

/// 一帧的用途标识。它在链路上是明文，所以只表达路由用途，不表达任何身份或时间信息。
const KIND_PREKEY_REQUEST: u8 = 0;
const KIND_PREKEY: u8 = 1;
const KIND_HELLO: u8 = 2;
const KIND_GRANT: u8 = 3;
const KIND_MESSAGE: u8 = 4;
const KIND_SESSION_READY: u8 = 5;
const KIND_SHARD_REQUEST: u8 = 6;
const KIND_SHARD_REPLY: u8 = 7;
const KIND_GROUP_LOG: u8 = 8;
const KIND_GROUP_KEY: u8 = 9;
const KIND_SUBSCRIBE: u8 = 10;
const KIND_GROUP_KEY_REQUEST: u8 = 11;

/// 节点之间的一帧。
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum NodeFrame {
    /// 「请把你的预共享包发给我」。
    PrekeyRequest,
    /// 我的预共享包（`PrekeyBundle` 的线格式）。
    Prekey(Vec<u8>),
    /// 我要发起一条会话（`SessionHello` 的线格式）。
    Hello(Vec<u8>),
    /// 频道分发信封（`ChannelGrant` 的线格式，本身已经是封好的）。
    Grant(Vec<u8>),
    /// 一段由消息服务封好的报文，原样交给它。
    Message(Vec<u8>),
    /// 「本端已经接受你的会话」。没有载荷，只用来让发起方不必猜时机。
    SessionReady,
    /// 一条分片请求（`meshline-storage` 的帧字节）。
    ShardRequest(Vec<u8>),
    /// 一条分片回执。只交给在等它的那次请求，不触发任何应答。
    ShardReply(Vec<u8>),
    /// 一个群的完整记录流（群主身份、群名与逐条签名的管理记录）。
    GroupLog(Vec<u8>),
    /// 一个群发送者的链起点（`SenderKeyDistribution` 的线格式）。
    GroupKey(Vec<u8>),
    /// 「我想订阅这个频道」（频道标识的字节）。所有者回一份分发信封。
    Subscribe(Vec<u8>),
    /// 「把你在这个群里的当前链再发我一次」（群标识的字节）。重启之后的兜底：成员手上还有自己那条
    /// 链，重装的本端却不再有它。
    GroupKeyRequest(Vec<u8>),
}

impl NodeFrame {
    /// 载荷长度（不含用途头），供属性测试核对编码长度。
    #[cfg(test)]
    fn body_len(&self) -> usize {
        match self {
            Self::PrekeyRequest | Self::SessionReady => 0,
            Self::Prekey(bytes)
            | Self::Hello(bytes)
            | Self::Grant(bytes)
            | Self::Message(bytes)
            | Self::ShardRequest(bytes)
            | Self::ShardReply(bytes)
            | Self::GroupLog(bytes)
            | Self::GroupKey(bytes)
            | Self::Subscribe(bytes)
            | Self::GroupKeyRequest(bytes) => bytes.len(),
        }
    }

    /// 编成字节。
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let (kind, body): (u8, &[u8]) = match self {
            Self::PrekeyRequest => (KIND_PREKEY_REQUEST, &[]),
            Self::Prekey(bytes) => (KIND_PREKEY, bytes),
            Self::Hello(bytes) => (KIND_HELLO, bytes),
            Self::Grant(bytes) => (KIND_GRANT, bytes),
            Self::Message(bytes) => (KIND_MESSAGE, bytes),
            Self::SessionReady => (KIND_SESSION_READY, &[]),
            Self::ShardRequest(bytes) => (KIND_SHARD_REQUEST, bytes),
            Self::ShardReply(bytes) => (KIND_SHARD_REPLY, bytes),
            Self::GroupLog(bytes) => (KIND_GROUP_LOG, bytes),
            Self::GroupKey(bytes) => (KIND_GROUP_KEY, bytes),
            Self::Subscribe(bytes) => (KIND_SUBSCRIBE, bytes),
            Self::GroupKeyRequest(bytes) => (KIND_GROUP_KEY_REQUEST, bytes),
        };
        let mut out = Vec::with_capacity(1 + body.len());
        out.push(kind);
        out.extend_from_slice(body);
        out
    }

    /// 解回一帧。
    ///
    /// # Errors
    ///
    /// 空载荷或未知用途标识时返回错误；节点不会猜一个用途去处理不可信的字节。
    pub fn decode(bytes: &[u8]) -> Result<Self, ChannelError> {
        let (kind, body) = bytes.split_first().ok_or(ChannelError::Malformed {
            kind: ChannelKind::Internet,
            reason: "an empty payload carries no node frame",
        })?;
        let body = body.to_vec();
        match *kind {
            KIND_PREKEY_REQUEST => Ok(Self::PrekeyRequest),
            KIND_PREKEY => Ok(Self::Prekey(body)),
            KIND_HELLO => Ok(Self::Hello(body)),
            KIND_GRANT => Ok(Self::Grant(body)),
            KIND_MESSAGE => Ok(Self::Message(body)),
            KIND_SESSION_READY => Ok(Self::SessionReady),
            KIND_SHARD_REQUEST => Ok(Self::ShardRequest(body)),
            KIND_SHARD_REPLY => Ok(Self::ShardReply(body)),
            KIND_GROUP_LOG => Ok(Self::GroupLog(body)),
            KIND_GROUP_KEY => Ok(Self::GroupKey(body)),
            KIND_SUBSCRIBE => Ok(Self::Subscribe(body)),
            KIND_GROUP_KEY_REQUEST => Ok(Self::GroupKeyRequest(body)),
            _ => Err(ChannelError::Malformed {
                kind: ChannelKind::Internet,
                reason: "unknown node frame kind",
            }),
        }
    }
}

#[cfg(test)]
mod tests;
