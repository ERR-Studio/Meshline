//! 一片分片在链路上的定界帧。
//!
//! 一帧 = `用途(1) ‖ 版本(1) ‖ 正文长度(4，大端) ‖ 正文`。正文长度是**唯一**的分界依据，解码
//! 器不接受长度与字节数不符的帧，也不接受超过 [`MAX_FRAME`] 的帧——没有长度上界就是给对端一个
//! 让本端按它写的数字分配内存的入口。
//!
//! 帧里只有键、随机数、摘要、签名与分片字节：没有发送方、接收方、时间戳等任何可以据以绘制
//! 通信关系图谱的字段（`C-SEC-6`）。分片字节本身属于密文。
//!
//! 分工：`kind` 是用途码与拒绝理由，`shape` 是帧本身的形状，`wire` 是定长字段的转写与签名
//! 覆盖范围，`codec` 才是编解码。

mod codec;
mod kind;
#[cfg(test)]
mod props;
mod shape;
#[cfg(test)]
mod tests;
mod wire;

pub use codec::MAX_FRAME;
pub use kind::{
    KIND_ABSENT, KIND_BYTES, KIND_CORRUPT, KIND_DELETE, KIND_GET, KIND_PUT, KIND_REFUSED,
    KIND_STORED, Refusal, ShardProof,
};
pub use shape::ShardFrame;
pub use wire::{KEY_LEN, NONCE_LEN, SIGNATURE_LEN, VERSION, key_bytes, transcript};

use meshline_core::DeviceId;

use crate::shard::DIGEST_LEN;

/// 用途、版本与正文长度。
///
/// 长度是 32 位而不是 16 位：一片的下限就是 64 KiB，`u16` 连一个合法的最小分片都装不下。
pub(crate) const HEAD_LEN: usize = 6;

/// 帧内所有定长字段的总宽度，含一个拒绝码。
pub const OVERHEAD: usize =
    HEAD_LEN + KEY_LEN + NONCE_LEN + DIGEST_LEN + DeviceId::LEN + SIGNATURE_LEN + 1;

/// 分片字节在一帧里的宽度上限（供配额与容量估算引用）。
#[must_use]
pub const fn max_body() -> usize {
    MAX_FRAME - OVERHEAD
}

/// 没有摘要的用途（删除请求）在签名转写里用的占位值。
#[must_use]
pub(crate) fn no_digest() -> crate::shard::ShardDigest {
    crate::shard::ShardDigest::from_bytes([0_u8; DIGEST_LEN])
}

pub(crate) fn malformed(reason: &'static str) -> crate::StorageError {
    crate::StorageError::Frame { reason }
}
