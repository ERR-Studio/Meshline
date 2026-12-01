// SPDX-License-Identifier: GPL-3.0-or-later
//! 帧的只读访问：谁在场、签名覆盖什么。

use crate::shard::ShardDigest;

use super::NONCE_LEN;
use super::kind::{
    ChunkMeta, KIND_ABSENT, KIND_BYTES, KIND_CHUNK, KIND_COMMIT, KIND_CORRUPT, KIND_DELETE,
    KIND_GET, KIND_GET_CHUNK, KIND_PUT, KIND_PUT_CHUNK, KIND_REFUSED, KIND_STORED, Refusal,
    ShardProof,
};
use super::shape::ShardFrame;
use crate::store::ShardKey;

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
            Self::PutChunk { .. } => KIND_PUT_CHUNK,
            Self::GetChunk { .. } => KIND_GET_CHUNK,
            Self::Commit { .. } => KIND_COMMIT,
            Self::Chunk { .. } => KIND_CHUNK,
        }
    }

    /// 是否是一条回执（回执不会被当成请求处理）。
    ///
    /// 这是**列出来的**，不是「用途码大于某个数」：分段把新的请求码排在了回执码后面，用序号
    /// 判断会把一段分片当成回执丢掉。
    #[must_use]
    pub const fn is_reply(&self) -> bool {
        matches!(
            self,
            Self::Stored { .. }
                | Self::Bytes { .. }
                | Self::Absent { .. }
                | Self::Refused { .. }
                | Self::Corrupt { .. }
                | Self::Chunk { .. }
        )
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
            | Self::Corrupt { key, .. }
            | Self::PutChunk { key, .. }
            | Self::GetChunk { key, .. }
            | Self::Commit { key, .. }
            | Self::Chunk { key, .. } => key,
        }
    }

    /// 随机数；回执的随机数与它对应的请求相同。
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
            | Self::Corrupt { nonce, .. }
            | Self::PutChunk { nonce, .. }
            | Self::GetChunk { nonce, .. }
            | Self::Commit { nonce, .. }
            | Self::Chunk { nonce, .. } => nonce,
        }
    }

    /// 这一帧带的摘要：分段帧带的是**整片**的摘要。
    #[must_use]
    pub const fn digest(&self) -> Option<ShardDigest> {
        match self {
            Self::Put { digest, .. }
            | Self::Get { digest, .. }
            | Self::Bytes { digest, .. }
            | Self::PutChunk { digest, .. }
            | Self::GetChunk { digest, .. }
            | Self::Commit { digest, .. }
            | Self::Chunk { digest, .. } => Some(*digest),
            _ => None,
        }
    }

    /// 这一帧带的正文。
    #[must_use]
    pub fn body(&self) -> &[u8] {
        match self {
            Self::Put { body, .. }
            | Self::Bytes { body, .. }
            | Self::PutChunk { body, .. }
            | Self::Chunk { body, .. } => body,
            _ => &[],
        }
    }

    /// 签名。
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
            | Self::Corrupt { proof, .. }
            | Self::PutChunk { proof, .. }
            | Self::GetChunk { proof, .. }
            | Self::Commit { proof, .. }
            | Self::Chunk { proof, .. } => proof,
        }
    }

    /// 拒绝理由（只有拒绝帧有）。
    #[must_use]
    pub const fn refusal(&self) -> Option<Refusal> {
        match self {
            Self::Refused { refusal, .. } => Some(*refusal),
            _ => None,
        }
    }

    /// 分段描述（分段帧有）。
    #[must_use]
    pub const fn meta(&self) -> Option<ChunkMeta> {
        match self {
            Self::PutChunk { meta, .. } | Self::Commit { meta, .. } | Self::Chunk { meta, .. } => {
                Some(*meta)
            }
            _ => None,
        }
    }

    /// 收件端对「这一片是否活得过重启」的声明。
    #[must_use]
    pub const fn durable(&self) -> bool {
        match self {
            Self::Stored { durable, .. } => *durable,
            _ => false,
        }
    }

    /// 签名覆盖的尾部：摘要之外那些必须被绑进签名的字段。
    ///
    /// 摘要由调用方给出（见 [`super::transcript`]），其余字段都必须在这里出现，否则对端可以改
    /// 了分段号或持久性声明再重放同一条签名。
    #[must_use]
    pub fn signed_tail(&self) -> Vec<u8> {
        match self {
            Self::PutChunk { meta, .. } | Self::Commit { meta, .. } | Self::Chunk { meta, .. } => {
                meta.to_bytes().to_vec()
            }
            Self::GetChunk {
                index, max_body, ..
            } => {
                let mut out = Vec::with_capacity(6);
                out.extend_from_slice(&index.to_be_bytes());
                out.extend_from_slice(&max_body.to_be_bytes());
                out
            }
            Self::Stored { durable, .. } => vec![u8::from(*durable)],
            _ => Vec::new(),
        }
    }
}
