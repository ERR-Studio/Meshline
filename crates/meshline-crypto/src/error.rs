// SPDX-License-Identifier: GPL-3.0-or-later
//! `meshline-crypto` 的失败原因。
//!
//! 解码路径共用 [`CryptoError::Malformed`]；解密与签名校验失败各自只有一种错误，
//! 不区分具体哪一步出错，避免错误信息成为旁路。

use meshline_core::DeviceId;

/// 本 crate 内通行的结果别名。
pub type Result<T> = core::result::Result<T, CryptoError>;

/// 密码学路径上能够表达的全部失败原因。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CryptoError {
    /// 线格式长度、分隔或取值不符合该结构的约束。
    #[error("malformed encoding: {what}")]
    Malformed {
        /// 具体的非法之处，用于定位与测试断言。
        what: &'static str,
    },
    /// 线格式头部版本号不是本实现认识的版本。
    #[error("unsupported wire version: {version}")]
    UnknownVersion {
        /// 读到的版本号。
        version: u8,
    },
    /// 校验和或检查字符不符，说明数据被截断或被改动。
    #[error("checksum mismatch")]
    BadChecksum,
    /// 签名无法用给定公钥验证。
    #[error("signature verification failed")]
    InvalidSignature,
    /// 记录里各字段互相矛盾（例如设备标识与设备公钥不是同一把钥匙）。
    #[error("binding mismatch: {what}")]
    IdentityMismatch {
        /// 互相矛盾的那一组字段。
        what: &'static str,
    },
    /// 登记簿中没有这台设备，无法吊销或验证其签名。
    #[error("unknown device: {device}")]
    UnknownDevice {
        /// 被操作的设备。
        device: DeviceId,
    },
    /// 该设备子密钥已被吊销，不得再次授权，其签名也不再被接受。
    #[error("device subkey is revoked: {device}")]
    DeviceRevoked {
        /// 被操作的设备。
        device: DeviceId,
    },
    /// 授权记录的 90 天有效期已经过去（ADR-0006）。
    #[error("device authorization expired at {valid_until_ms}")]
    AuthorizationExpired {
        /// 记录到期时刻，Unix 毫秒。
        valid_until_ms: u64,
    },
    /// 同一份记录或同一个序号被二次提交。
    #[error("replayed record: {what}")]
    Replay {
        /// 被识别出的重放形态。
        what: &'static str,
    },
    /// 单调序号没有向前推进，记录被拒绝。
    #[error("sequence out of order: highest {highest}, got {got}")]
    SequenceOutOfOrder {
        /// 该身份已接受的最高序号。
        highest: u64,
        /// 本次记录携带的序号。
        got: u64,
    },
    /// 身份绑定的记录属于另一个身份。
    #[error("record belongs to another identity")]
    WrongIdentity,
    /// 设备数量超过本实现的容量上限。
    #[error("too many devices: at most {max}")]
    TooManyDevices {
        /// 容量上限。
        max: usize,
    },
    /// 文本字段超过该结构的长度上限。
    #[error("field {field} exceeds {max} bytes")]
    TextTooLong {
        /// 字段名。
        field: &'static str,
        /// 该字段的字节上限。
        max: usize,
    },
    /// 两个不同的联系人邀请得到同一个短码。
    #[error("short code collision")]
    ShortCodeCollision,
    /// 双方比对用确认摘要不一致，交换必须中止。
    #[error("confirmation digest mismatch")]
    ConfirmationMismatch,
    /// 密文无法解开：密钥不符、被截断或被改动。
    #[error("decryption failed")]
    DecryptionFailed,
    /// 会话消息的计数器不连续，说明丢包或重放。
    #[error("message counter out of order: expected {expected}, got {got}")]
    CounterOutOfOrder {
        /// 接收端期望的计数器。
        expected: u64,
        /// 收到消息携带的计数器。
        got: u64,
    },
    /// 会话代次不符：一方已经换钥，另一方还在用旧密钥。
    #[error("session generation mismatch: current {current}, got {got}")]
    GenerationMismatch {
        /// 本端当前代次。
        current: u32,
        /// 报文携带的代次。
        got: u32,
    },
    /// 当前代次的消息预算已经用尽，必须先换钥。
    #[error("session key budget exhausted, rekey required")]
    RekeyRequired,
    /// 本端缓存的密钥链已经越过收到的分发记录。
    #[error("sender key chain has moved past the distribution: cached {cached}, got {got}")]
    StaleDistribution {
        /// 本地缓存的纪元。
        cached: u32,
        /// 分发记录携带的纪元。
        got: u32,
    },
    /// 群组或 Channel 标识与密钥不匹配。
    #[error("channel key does not belong to this channel")]
    WrongChannel,
    /// Channel 的纪元计数器已经用尽，无法再抬高一代。
    #[error("channel epoch exhausted")]
    EpochExhausted,
    /// 身份标识的文本形式不合法。
    #[error("invalid identity identifier text")]
    InvalidIdentityText,
    /// 混合密钥协商失败：公钥或被封装密钥无效。
    #[error("key agreement failed")]
    AgreementFailed,
}

impl CryptoError {
    /// 构造一个「这一段线格式不合法」的错误。
    pub(crate) const fn malformed(what: &'static str) -> Self {
        Self::Malformed { what }
    }
}
