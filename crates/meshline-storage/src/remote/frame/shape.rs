// SPDX-License-Identifier: GPL-3.0-or-later
//! 帧的形状与只读访问。
//!
//! 每种用途共用一套定长字段：键、随机数、可选摘要、可选分段描述、可选正文、签名；用途决定
//! 谁在场。[`ShardFrame::signed_tail`] 给出这一帧里**除摘要之外**被签名覆盖的那些字段，签名
//! 因此不会漏掉分段号、段数或持久性声明。

use crate::{shard::ShardDigest, store::ShardKey};

use super::NONCE_LEN;
use super::kind::{ChunkMeta, Refusal, ShardProof};

/// 一帧的来源或去向。
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ShardFrame {
    /// 请替我存下这一片（整片一帧）。
    Put {
        /// 寻址键。
        key: ShardKey,
        /// 本次请求的随机数。
        nonce: [u8; NONCE_LEN],
        /// 整片的摘要，收件端据此核对。
        digest: ShardDigest,
        /// 分片字节。
        body: Vec<u8>,
        /// 发送方的设备签名。
        proof: ShardProof,
    },
    /// 把这一片给我（整片一帧）。
    Get {
        /// 寻址键。
        key: ShardKey,
        /// 本次请求的随机数。
        nonce: [u8; NONCE_LEN],
        /// 请求方期望的摘要。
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
    /// 收下了。`durable` 表示这一片此刻是否在活得过重启的仓库里。
    Stored {
        /// 寻址键。
        key: ShardKey,
        /// 对应请求的随机数。
        nonce: [u8; NONCE_LEN],
        /// 收件端签下的持久性声明。
        durable: bool,
        /// 收件端的设备签名。
        proof: ShardProof,
    },
    /// 这就是那一片（整片一帧）。
    Bytes {
        /// 寻址键。
        key: ShardKey,
        /// 对应请求的随机数。
        nonce: [u8; NONCE_LEN],
        /// 整片的摘要。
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
    /// 存下这一片的一段。
    PutChunk {
        /// 寻址键。
        key: ShardKey,
        /// 本次请求的随机数。
        nonce: [u8; NONCE_LEN],
        /// **整片**的摘要。
        digest: ShardDigest,
        /// 这一段在整片里的位置。
        meta: ChunkMeta,
        /// 这一段的字节。
        body: Vec<u8>,
        /// 发送方的设备签名。
        proof: ShardProof,
    },
    /// 给我这一片的第几段；`max_body` 是请求方能接下的最大正文。
    GetChunk {
        /// 寻址键。
        key: ShardKey,
        /// 本次请求的随机数。
        nonce: [u8; NONCE_LEN],
        /// 请求方期望的**整片**摘要。
        digest: ShardDigest,
        /// 第几段。
        index: u16,
        /// 请求方一帧能接下的最大正文。
        max_body: u32,
        /// 发送方的设备签名。
        proof: ShardProof,
    },
    /// 分段都齐了，请核对整片摘要并落盘。
    Commit {
        /// 寻址键。
        key: ShardKey,
        /// 本次请求的随机数。
        nonce: [u8; NONCE_LEN],
        /// **整片**的摘要。
        digest: ShardDigest,
        /// 这一片一共几段、多少字节。
        meta: ChunkMeta,
        /// 发送方的设备签名。
        proof: ShardProof,
    },
    /// 这就是那一片的第几段。
    Chunk {
        /// 寻址键。
        key: ShardKey,
        /// 对应请求的随机数。
        nonce: [u8; NONCE_LEN],
        /// 整片的摘要。
        digest: ShardDigest,
        /// 这一段在整片里的位置。
        meta: ChunkMeta,
        /// 这一段的字节。
        body: Vec<u8>,
        /// 收件端的设备签名。
        proof: ShardProof,
    },
}
