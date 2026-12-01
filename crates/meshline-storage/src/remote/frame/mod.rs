// SPDX-License-Identifier: GPL-3.0-or-later
//! 一片分片在链路上的定界帧。
//!
//! 一帧 = `用途(1) ‖ 版本(1) ‖ 正文长度(4，大端) ‖ 正文`。正文长度是**唯一**的分界依据，解码
//! 器不接受长度与字节数不符的帧，也不接受超过 [`MAX_FRAME`] 的帧——没有长度上界就是给对端一个
//! 让本端按它写的数字分配内存的入口。
//!
//! 帧里只有键、随机数、摘要、分段描述、持久性声明、签名与分片字节：没有发送方、接收方、时间
//! 戳等任何可以据以绘制通信关系图谱的字段（`C-SEC-6`）。分片字节本身属于密文。
//!
//! **一片可以跨多帧**：一片超过链路单帧上限时，发送端按 [`chunk_body`] 切成若干段，每段带
//! （段号、段数、整片字节数），收件端按段号拼回整片、核对整片摘要后才落盘。段数写在签名覆盖
//! 的转写里，所以对端改不动它。
//!
//! 分工：`kind` 是用途码、拒绝理由、分段描述与签名，`shape` 是帧本身的形状，`access` 是只读
//! 访问，`wire` 是定长字段的转写与签名覆盖范围，`codec` 才是编解码。

mod access;
mod codec;
mod encode;
mod kind;
#[cfg(test)]
mod props;
mod shape;
#[cfg(test)]
mod tests;
mod wire;

pub use codec::MAX_FRAME;
pub use kind::{
    ChunkMeta, KIND_ABSENT, KIND_BYTES, KIND_CHUNK, KIND_COMMIT, KIND_CORRUPT, KIND_DELETE,
    KIND_GET, KIND_GET_CHUNK, KIND_PUT, KIND_PUT_CHUNK, KIND_REFUSED, KIND_STORED, Refusal,
    ShardProof,
};
pub use shape::ShardFrame;
pub use wire::{KEY_LEN, NONCE_LEN, SIGNATURE_LEN, VERSION, key_bytes, transcript};

use meshline_core::DeviceId;

use crate::shard::DIGEST_LEN;

/// 用途、版本与正文长度。
///
/// 长度是 32 位而不是 16 位：一片的下限就是 64 KiB，`u16` 连一个合法的最小分片都装不下。
pub(crate) const HEAD_LEN: usize = 6;

/// 帧内定长字段的总宽度，含一个可选的拒绝码或标志字节。
pub const OVERHEAD: usize =
    HEAD_LEN + KEY_LEN + NONCE_LEN + DIGEST_LEN + DeviceId::LEN + SIGNATURE_LEN + 1;

/// 分片字节在一帧里的宽度上限（供配额与容量估算引用）。
#[must_use]
pub const fn max_body() -> usize {
    MAX_FRAME - OVERHEAD
}

/// 一段分片在一帧里能装下的最大字节数。
///
/// 比 [`max_body`] 少一个分段描述：分段帧的段号、段数与整片长度也在同一帧里。
#[must_use]
pub const fn chunk_body() -> usize {
    MAX_FRAME - OVERHEAD - kind::ChunkMeta::LEN
}

/// 没有摘要的用途（删除请求）在签名转写里用的占位值。
#[must_use]
pub(crate) fn no_digest() -> crate::shard::ShardDigest {
    crate::shard::ShardDigest::from_bytes([0_u8; DIGEST_LEN])
}

pub(crate) fn malformed(reason: &'static str) -> crate::StorageError {
    crate::StorageError::Frame { reason }
}
