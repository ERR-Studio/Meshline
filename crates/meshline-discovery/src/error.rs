// SPDX-License-Identifier: GPL-3.0-or-later
//! 发现层的错误类型。
//!
//! 所有可能触达网络输入的地方都返回错误而不是 panic：记录字节、bootstrap 版本、代理答复都可能
//! 来自陌生人。

/// 发现层的错误。
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum DiscoveryError {
    /// 操作系统随机源不可用，无法生成钥匙或信箱键。
    #[error("randomness unavailable: {0}")]
    Randomness(&'static str),
    /// 输入的字节不是合法的记录或键。
    #[error("malformed discovery input: {reason}")]
    Malformed {
        /// 具体的非法之处。
        reason: &'static str,
    },
    /// 签名校验失败。
    #[error("signature verification failed: {what}")]
    Signature {
        /// 哪一处签名没通过。
        what: &'static str,
    },
    /// 记录与它声称的键不一致（键派生自签发者与主题）。
    #[error("record {kind} does not belong to the key it was fetched under")]
    KeyMismatch {
        /// 记录类型。
        kind: crate::key::RecordKind,
    },
    /// 记录已过期，或声明的有效期超过该类型的上限。
    #[error("record {kind} is not live: {reason}")]
    Expired {
        /// 记录类型。
        kind: crate::key::RecordKind,
        /// 为什么不算有效。
        reason: &'static str,
    },
    /// 本地写入配额已用完。
    #[error("write quota exhausted for {kind}")]
    QuotaExceeded {
        /// 记录类型。
        kind: crate::key::RecordKind,
    },
    /// 入网时没有任何一条发现路径可用。
    #[error("no discovery path produced a peer: {reason}")]
    NoPeers {
        /// 两条路径各自的结果。
        reason: &'static str,
    },
    /// DHT 层失败。
    #[error("dht: {0}")]
    Dht(#[from] meshline_internet::DhtError),
    /// 互联网通道启动失败。
    #[error("channel: {0}")]
    Channel(#[from] meshline_internet::InternetError),
    /// bootstrap 版本被拒绝。
    #[error("bootstrap publication rejected: {0}")]
    Bootstrap(#[from] crate::bootstrap::Rejection),
}
