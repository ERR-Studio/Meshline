// SPDX-License-Identifier: GPL-3.0-or-later
//! 九类记录的负载（ADR-0012 第 2 节表格）。
//!
//! 每个负载只带 ADR 表格里写的字段，**没有一个字段描述通信关系**（`C-SEC-8`）：没有好友、没有
//! 群成员、没有订阅者身份，也没有会话标识。`peer`/`relay`/`storage` 只有可达性与容量，`mailbox`
//! 只有信箱公钥，`channel`/`inbox` 只有频道标识与天序号。
//!
//! 每个负载都能算出它**必须**挂在哪个键上（[`Payload::expected_key`]）。这就是「自校验」：一份
//! 被搬到别的键下的记录在对端那里直接失效，不需要任何外部目录。

mod codec;
mod info;

pub use info::{ChannelInfo, PeerInfo, RelayInfo, StorageInfo};

use crate::digest::digest;
use crate::key::{DayBucket, RecordKey, RecordKind};

/// 一条记录的负载。
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Payload {
    /// 节点的可达性。
    Peer(PeerInfo),
    /// 中继的容量与价格档。
    Relay(RelayInfo),
    /// 存储节点的容量与质押。
    Storage(StorageInfo),
    /// 信箱公钥。键是随机的，负载里带着它自己，以便把记录钉回那个随机键。
    Mailbox {
        /// 这个信箱的随机键。
        key: [u8; 32],
        /// 信箱公钥。
        public_key: [u8; 32],
        /// 下一跳提示。
        next_hop: Option<String>,
    },
    /// 频道订阅请求队列（ADR-0011）。
    Inbox(ChannelInfo),
    /// 频道描述符。
    Channel(ChannelInfo),
    /// 加密的分片清单（ADR-0005）。
    Manifest {
        /// 内容根。
        content_root: [u8; 32],
        /// 分片清单的密文。
        manifest: Vec<u8>,
    },
    /// 签名的 bootstrap 列表。负载本身就是一份可转发、自签名的版本。
    Bootstrap(Vec<u8>),
    /// 指向链上吊销记录的指针。
    Revocation {
        /// 被吊销的身份标识。
        identity: [u8; 32],
        /// 链上记录引用。
        chain_ref: [u8; 32],
    },
}

impl Payload {
    /// 与该负载匹配的记录类型。
    #[must_use]
    pub const fn kind(&self) -> RecordKind {
        match self {
            Self::Peer(_) => RecordKind::Peer,
            Self::Relay(_) => RecordKind::Relay,
            Self::Storage(_) => RecordKind::Storage,
            Self::Mailbox { .. } => RecordKind::Mailbox,
            Self::Inbox(_) => RecordKind::Inbox,
            Self::Channel(_) => RecordKind::Channel,
            Self::Manifest { .. } => RecordKind::Manifest,
            Self::Bootstrap(_) => RecordKind::Bootstrap,
            Self::Revocation { .. } => RecordKind::Revocation,
        }
    }

    /// 这条负载必须挂在哪个键上。`signer` 是记录签发者的公钥。
    ///
    /// `peer`/`relay`/`storage` 与三个自证类型不同：它们的主题就是签发者自己，所以键由签发者
    /// 公钥算出；其余类型在负载里带着自己的主题字段。
    #[must_use]
    pub fn expected_key(&self, signer: &[u8; 32]) -> RecordKey {
        match self {
            Self::Peer(_) => RecordKey::peer(signer),
            Self::Relay(_) => RecordKey::relay(signer),
            Self::Storage(_) => RecordKey::storage(signer),
            Self::Mailbox { key, .. } => RecordKey::from_bytes(*key),
            Self::Inbox(info) => {
                RecordKey::inbox(&info.channel_id, DayBucket::from_index(info.day))
            }
            Self::Channel(info) => {
                RecordKey::channel(&info.channel_id, DayBucket::from_index(info.day))
            }
            Self::Manifest { content_root, .. } => RecordKey::manifest(content_root),
            Self::Bootstrap(_) => RecordKey::bootstrap(),
            Self::Revocation { identity, .. } => RecordKey::revocation(identity),
        }
    }
}

/// 记录签名覆盖的摘要输入：类型、键、签发时间、有效期与负载。
#[must_use]
pub(crate) fn transcript(
    kind: RecordKind,
    key: &RecordKey,
    issued_at: u64,
    ttl: u32,
    body: &[u8],
) -> [u8; 32] {
    digest(
        "meshline/record.v1",
        &[
            &[kind.code()],
            key.as_bytes(),
            &issued_at.to_be_bytes(),
            &ttl.to_be_bytes(),
            body,
        ],
    )
}
