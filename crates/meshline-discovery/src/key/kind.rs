// SPDX-License-Identifier: GPL-3.0-or-later
//! 记录类型：ADR-0012 第 2 节表格里的九行。
//!
//! 每种类型有自己的域分隔标签、TTL 上限与「键是否按天换桶」。类型集合是封闭的：新增一种类型
//! 要先改 ADR，不是改这个枚举。

use std::time::Duration;

use crate::DiscoveryError;
use crate::key::DAY_SECONDS;

/// ADR-0012 列出的九种记录类型。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Hash)]
pub enum RecordKind {
    /// 节点的可达性记录：多地址、观察地址、下一次打洞时间。
    Peer,
    /// 中继节点的容量与价格提示。
    Relay,
    /// 存储节点的容量与质押提示。
    Storage,
    /// 信箱公钥；键是随机的，不派生自任何稳定标识。
    Mailbox,
    /// 频道订阅请求队列，按天换键。
    Inbox,
    /// 频道描述符，按天换键。
    Channel,
    /// 加密的分片清单。
    Manifest,
    /// 签名的 bootstrap 列表。
    Bootstrap,
    /// 指向链上吊销记录的指针。
    Revocation,
}

impl RecordKind {
    /// 全部九种类型，顺序与 ADR 表格一致。
    pub const ALL: [Self; 9] = [
        Self::Peer,
        Self::Relay,
        Self::Storage,
        Self::Mailbox,
        Self::Inbox,
        Self::Channel,
        Self::Manifest,
        Self::Bootstrap,
        Self::Revocation,
    ];

    /// 线格式上的类型字节。
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Peer => 1,
            Self::Relay => 2,
            Self::Storage => 3,
            Self::Mailbox => 4,
            Self::Inbox => 5,
            Self::Channel => 6,
            Self::Manifest => 7,
            Self::Bootstrap => 8,
            Self::Revocation => 9,
        }
    }

    /// 由类型字节还原。
    ///
    /// # Errors
    ///
    /// 未知类型字节返回 [`DiscoveryError::Malformed`]。
    pub fn from_code(code: u8) -> Result<Self, DiscoveryError> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.code() == code)
            .ok_or(DiscoveryError::Malformed {
                reason: "unknown record type",
            })
    }

    /// 键派生用的域分隔标签。
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Peer => "meshline/peer",
            Self::Relay => "meshline/relay",
            Self::Storage => "meshline/storage",
            Self::Mailbox => "meshline/mailbox",
            Self::Inbox => "meshline/inbox",
            Self::Channel => "meshline/channel",
            Self::Manifest => "meshline/manifest",
            Self::Bootstrap => "meshline/bootstrap",
            Self::Revocation => "meshline/rev",
        }
    }

    /// 该类型的 TTL 上限。
    #[must_use]
    pub const fn max_ttl(self) -> Duration {
        match self {
            Self::Peer => Duration::from_secs(3600),
            Self::Relay | Self::Storage => Duration::from_secs(1800),
            Self::Mailbox => Duration::from_secs(7200),
            Self::Inbox => Duration::from_secs(8 * DAY_SECONDS),
            Self::Channel => Duration::from_secs(2 * DAY_SECONDS),
            Self::Manifest => Duration::from_secs(30 * DAY_SECONDS),
            Self::Bootstrap | Self::Revocation => Duration::from_secs(DAY_SECONDS),
        }
    }

    /// 键是否按天换桶。
    #[must_use]
    pub const fn is_day_bucketed(self) -> bool {
        matches!(self, Self::Inbox | Self::Channel)
    }
}

impl core::fmt::Display for RecordKind {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.label().trim_start_matches("meshline/"))
    }
}
