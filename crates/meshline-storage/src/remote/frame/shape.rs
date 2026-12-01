//! 帧的形状与只读访问。
//!
//! 八种用途共用一套定长字段：键、随机数、可选摘要、可选正文、签名；用途决定谁在场。

use crate::{shard::ShardDigest, store::ShardKey};

use super::NONCE_LEN;
use super::kind::{
    KIND_ABSENT, KIND_BYTES, KIND_CORRUPT, KIND_DELETE, KIND_GET, KIND_PUT, KIND_REFUSED,
    KIND_STORED, Refusal, ShardProof,
};

/// 一片分片在链路上的一句话。
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ShardFrame {
    /// 请替我存下这一片。
    Put {
        /// 寻址键。
        key: ShardKey,
        /// 本次请求的随机数。
        nonce: [u8; NONCE_LEN],
        /// 分片字节的摘要，收件端据此核对。
        digest: ShardDigest,
        /// 分片字节。
        body: Vec<u8>,
        /// 发送方的设备签名。
        proof: ShardProof,
    },
    /// 把这一片给我。
    Get {
        /// 寻址键。
        key: ShardKey,
        /// 本次请求的随机数。
        nonce: [u8; NONCE_LEN],
        /// 请求方期望的摘要：对端只能按它回应，给了别的字节就会被拒收。
        digest: ShardDigest,
        /// 发送方的设备签名。
        proof: ShardProof,
    },
    /// 请删掉这一片。对端必须拒绝（`C-MSG-4`）。
    Delete {
        /// 寻址键。
        key: ShardKey,
        /// 本次请求的随机数。
        nonce: [u8; NONCE_LEN],
        /// 发送方的设备签名。
        proof: ShardProof,
    },
    /// 收下了。
    Stored {
        /// 寻址键。
        key: ShardKey,
        /// 对应请求的随机数。
        nonce: [u8; NONCE_LEN],
        /// 收件端的设备签名。
        proof: ShardProof,
    },
    /// 这就是那一片。
    Bytes {
        /// 寻址键。
        key: ShardKey,
        /// 对应请求的随机数。
        nonce: [u8; NONCE_LEN],
        /// 分片字节的摘要。
        digest: ShardDigest,
        /// 分片字节。
        body: Vec<u8>,
        /// 收件端的设备签名。
        proof: ShardProof,
    },
    /// 没有这一片。
    Absent {
        /// 寻址键。
        key: ShardKey,
        /// 对应请求的随机数。
        nonce: [u8; NONCE_LEN],
        /// 收件端的设备签名。
        proof: ShardProof,
    },
    /// 拒绝了。
    Refused {
        /// 寻址键。
        key: ShardKey,
        /// 对应请求的随机数。
        nonce: [u8; NONCE_LEN],
        /// 拒绝理由。
        refusal: Refusal,
        /// 收件端的设备签名。
        proof: ShardProof,
    },
    /// 本端存的那一片与请求里的摘要不符。
    Corrupt {
        /// 寻址键。
        key: ShardKey,
        /// 对应请求的随机数。
        nonce: [u8; NONCE_LEN],
        /// 收件端的设备签名。
        proof: ShardProof,
    },
}

impl ShardFrame {
    /// 用途码。签名覆盖它，所以回执不能被当成请求重放。
    #[must_use]
    pub const fn kind(&self) -> u8 {
        match self {
            Self::Put { .. } => KIND_PUT,
            Self::Get { .. } => KIND_GET,
            Self::Delete { .. } => KIND_DELETE,
            Self::Stored { .. } => KIND_STORED,
            Self::Bytes { .. } => KIND_BYTES,
            Self::Absent { .. } => KIND_ABSENT,
            Self::Refused { .. } => KIND_REFUSED,
            Self::Corrupt { .. } => KIND_CORRUPT,
        }
    }

    /// 是否是一条回执（回执不会被当成请求处理）。
    #[must_use]
    pub const fn is_reply(&self) -> bool {
        self.kind() >= KIND_STORED
    }

    /// 寻址键。
    #[must_use]
    pub const fn key(&self) -> &ShardKey {
        match self {
            Self::Put { key, .. }
            | Self::Get { key, .. }
            | Self::Delete { key, .. }
            | Self::Stored { key, .. }
            | Self::Bytes { key, .. }
            | Self::Absent { key, .. }
            | Self::Refused { key, .. }
            | Self::Corrupt { key, .. } => key,
        }
    }

    /// 随机数。
    #[must_use]
    pub const fn nonce(&self) -> &[u8; NONCE_LEN] {
        match self {
            Self::Put { nonce, .. }
            | Self::Get { nonce, .. }
            | Self::Delete { nonce, .. }
            | Self::Stored { nonce, .. }
            | Self::Bytes { nonce, .. }
            | Self::Absent { nonce, .. }
            | Self::Refused { nonce, .. }
            | Self::Corrupt { nonce, .. } => nonce,
        }
    }

    /// 这一帧的签名。
    #[must_use]
    pub const fn proof(&self) -> &ShardProof {
        match self {
            Self::Put { proof, .. }
            | Self::Get { proof, .. }
            | Self::Delete { proof, .. }
            | Self::Stored { proof, .. }
            | Self::Bytes { proof, .. }
            | Self::Absent { proof, .. }
            | Self::Refused { proof, .. }
            | Self::Corrupt { proof, .. } => proof,
        }
    }

    /// 这一帧里的摘要；没有摘要的用途返回 `None`。
    #[must_use]
    pub const fn digest(&self) -> Option<ShardDigest> {
        match self {
            Self::Put { digest, .. } | Self::Get { digest, .. } | Self::Bytes { digest, .. } => {
                Some(*digest)
            }
            _ => None,
        }
    }

    /// 分片字节；没有正文的用途返回空切片。
    #[must_use]
    pub fn body(&self) -> &[u8] {
        match self {
            Self::Put { body, .. } | Self::Bytes { body, .. } => body,
            _ => &[],
        }
    }

    /// 拒绝理由；不是拒绝帧时返回 `None`。
    #[must_use]
    pub const fn refusal(&self) -> Option<Refusal> {
        match self {
            Self::Refused { refusal, .. } => Some(*refusal),
            _ => None,
        }
    }
}
