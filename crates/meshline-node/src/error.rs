// SPDX-License-Identifier: GPL-3.0-or-later
//! 节点装配的错误类型。
//!
//! 每一种失败都指名下欠的是什么：配置写错、密钥缺失、某条链路还没接通、某个角色还没实现。
//! 节点不在任何一条上降级运行——启动失败就退出，运行期失败就报给调用方。

use std::time::Duration;

use crate::config::ConfigError;
use crate::keystore::KeystoreError;

/// 装配或运行节点时的失败。
#[derive(Debug, thiserror::Error)]
pub enum NodeError {
    /// 配置文件不合法。
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// 密钥文件缺失或不安全。
    #[error(transparent)]
    Keystore(#[from] KeystoreError),
    /// 本端状态解不开或封不上（钥匙不对、文件被改过、没有密钥库也没有口令）。
    #[error(transparent)]
    Vault(#[from] crate::vault::VaultError),
    /// 密码学操作失败。
    #[error(transparent)]
    Crypto(#[from] meshline_crypto::CryptoError),
    /// 通道失败。
    #[error(transparent)]
    Channel(#[from] meshline_transport::ChannelError),
    /// 互联网通道启动失败。
    #[error(transparent)]
    Internet(#[from] meshline_internet::InternetError),
    /// 消息服务失败。
    #[error(transparent)]
    Message(#[from] meshline_message::MessageError),
    /// 存储服务失败。
    #[error(transparent)]
    Storage(#[from] meshline_storage::StorageError),
    /// 存储服务的配置也不合法。
    #[error("storage is misconfigured: {reason}")]
    StorageConfig {
        /// 具体原因。
        reason: String,
    },
    /// 账本接缝失败。
    #[error(transparent)]
    Ledger(#[from] meshline_message::LedgerError),
    /// 内容存放接缝失败。
    #[error(transparent)]
    Blob(#[from] meshline_message::BlobError),
    /// 文件读写失败。
    #[error("{what}: {source}")]
    Io {
        /// 正在做什么。
        what: &'static str,
        /// 底层错误。
        #[source]
        source: std::io::Error,
    },
    /// 配置要求的能力在这个二进制里还没接通。启动时遇到它就失败，不假装已经生效。
    #[error("{what} is not available in this build: pending {pending}")]
    Unsupported {
        /// 缺的是什么。
        what: &'static str,
        /// 欠账落在哪里。
        pending: &'static str,
    },
    /// 对端还没建立会话，或者根本不在联系人簿里。
    #[error("no direct session with {peer}; exchange contacts and call open_direct first")]
    NoSession {
        /// 对端的身份指纹。
        peer: String,
    },
    /// 联系人材料不合法。
    #[error("contact is malformed: {reason}")]
    Contact {
        /// 具体原因。
        reason: String,
    },
    /// 等待某个事件超时。
    #[error("timed out after {after:?} waiting for {what}")]
    Timeout {
        /// 等的是什么。
        what: &'static str,
        /// 预算。
        after: Duration,
    },
    /// 创世构件里的条目全都过期了：节点仍能启动，但这份材料今天进不了网。
    #[error(
        "the genesis artifact has no live bootstrap entry: the newest one is {age_days} days old (issued {issued_at})"
    )]
    StaleGenesis {
        /// 最后一版的签发时间（Unix 秒）。
        issued_at: u64,
        /// 最新条目离现在多少天。
        age_days: u64,
    },
    /// 字节格式不合法。
    #[error("malformed bytes: {what}")]
    Malformed {
        /// 具体原因。
        what: &'static str,
    },
    /// 频道不在本端持有的频道表里。
    #[error("this node does not hold channel {channel}")]
    UnknownChannel {
        /// 被问到的频道标识。
        channel: String,
    },
    /// 群不在本端持有的群表里。
    #[error("this node does not hold group {group}")]
    UnknownGroup {
        /// 被问到的群标识。
        group: String,
    },
    /// 本端记得这个频道，但这次进程里没有它的钥匙（重启之后的常态）。
    #[error(
        "channel {channel} is known here but its key is not on disk; re-subscribe or re-create it"
    )]
    ChannelLocked {
        /// 频道标识。
        channel: String,
    },
    /// 本端没有这个身份的联系人记录。
    #[error("unknown contact {identity}")]
    UnknownContact {
        /// 被问到的身份标识。
        identity: String,
    },
}

impl NodeError {
    /// 一条明确的能力欠账。
    #[must_use]
    pub const fn unsupported(what: &'static str, pending: &'static str) -> Self {
        Self::Unsupported { what, pending }
    }
}
