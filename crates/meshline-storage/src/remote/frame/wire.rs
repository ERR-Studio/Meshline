// SPDX-License-Identifier: GPL-3.0-or-later
//! 定长字段的转写，以及签名覆盖的范围。
//!
//! 签名覆盖的是**转写**而不是原始字节：域分隔标签 + 用途 + 键 + 随机数 + 摘要 + 用途自己的
//! 尾部。用途码在签名里，「收下了」的回执就不能被当成「请存下」的请求重放；随机数在签名里，
//! 一次回执也只对得上它自己的那次请求；尾部在签名里，分段号、段数与持久性声明都改不动。

use meshline_core::{BlobId, DeviceId};

use super::kind::ChunkMeta;
use super::malformed;
use crate::{
    StorageError,
    shard::{DIGEST_LEN, ShardDigest},
    store::ShardKey,
};

/// 线上版本。
pub const VERSION: u8 = 2;
/// 寻址键的线上宽度：对象标识 + 世代 + 条带 + 条带内序号。
pub const KEY_LEN: usize = BlobId::LEN + 4 + 2 + 2;
/// 请求/回执的随机数宽度。
pub const NONCE_LEN: usize = 16;
/// 签名宽度（Ed25519）。
pub const SIGNATURE_LEN: usize = 64;
/// 签名里设备标识的宽度。
pub(crate) const DEVICE_LEN: usize = DeviceId::LEN;

/// 编码一个寻址键。
#[must_use]
pub fn key_bytes(key: &ShardKey) -> [u8; KEY_LEN] {
    let mut out = [0_u8; KEY_LEN];
    out[..BlobId::LEN].copy_from_slice(key.blob.as_bytes());
    out[BlobId::LEN..BlobId::LEN + 4].copy_from_slice(&key.generation.to_be_bytes());
    out[BlobId::LEN + 4..BlobId::LEN + 6].copy_from_slice(&key.stripe.to_be_bytes());
    out[BlobId::LEN + 6..].copy_from_slice(&key.index.to_be_bytes());
    out
}

/// 签名覆盖的转写。
///
/// `extra` 是这一帧用途自己的尾部（分段描述、取段时的段号与上限、持久性标志）。它必须与
/// 线上的字节一致，也必须在两端都按同一份规则拼出来——中间只差一个字节，签名就对不上。
#[must_use]
pub fn transcript(
    kind: u8,
    key: &ShardKey,
    nonce: &[u8; NONCE_LEN],
    digest: &ShardDigest,
    extra: &[u8],
) -> Vec<u8> {
    const LABEL: &[u8] = b"meshline.shard.v2";
    let mut out =
        Vec::with_capacity(LABEL.len() + 1 + KEY_LEN + NONCE_LEN + DIGEST_LEN + extra.len());
    out.extend_from_slice(LABEL);
    out.push(kind);
    out.extend_from_slice(&key_bytes(key));
    out.extend_from_slice(nonce);
    out.extend_from_slice(digest.as_bytes());
    out.extend_from_slice(extra);
    out
}

/// 按定宽逐段读一帧正文；每次取用都先核对余量，取不到就报截断，不会越界也不会猜。
pub(crate) struct Reader<'a> {
    rest: &'a [u8],
}

impl<'a> Reader<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        Self { rest: bytes }
    }

    fn take(&mut self, len: usize, reason: &'static str) -> Result<&'a [u8], StorageError> {
        if self.rest.len() < len {
            return Err(malformed(reason));
        }
        let (head, rest) = self.rest.split_at(len);
        self.rest = rest;
        Ok(head)
    }

    pub(crate) fn key(&mut self) -> Result<ShardKey, StorageError> {
        let bytes = self.take(KEY_LEN, "a frame carried a truncated shard key")?;
        let mut blob = [0_u8; BlobId::LEN];
        blob.copy_from_slice(&bytes[..BlobId::LEN]);
        // 下面三段切片的宽度由 KEY_LEN 固定给出，try_into 不会失败；失败就说明常量被改坏了。
        let generation = u32::from_be_bytes(
            bytes[BlobId::LEN..BlobId::LEN + 4]
                .try_into()
                .map_err(|_| malformed("the key generation is truncated"))?,
        );
        let stripe = u16::from_be_bytes(
            bytes[BlobId::LEN + 4..BlobId::LEN + 6]
                .try_into()
                .map_err(|_| malformed("the key stripe is truncated"))?,
        );
        let index = u16::from_be_bytes(
            bytes[BlobId::LEN + 6..]
                .try_into()
                .map_err(|_| malformed("the key shard index is truncated"))?,
        );
        Ok(ShardKey::new(
            BlobId::from_bytes(blob),
            generation,
            stripe,
            index,
        ))
    }

    pub(crate) fn nonce(&mut self) -> Result<[u8; NONCE_LEN], StorageError> {
        let bytes = self.take(NONCE_LEN, "a frame carried a truncated nonce")?;
        let mut nonce = [0_u8; NONCE_LEN];
        nonce.copy_from_slice(bytes);
        Ok(nonce)
    }

    pub(crate) fn digest(&mut self) -> Result<ShardDigest, StorageError> {
        let bytes = self.take(DIGEST_LEN, "a frame carried a truncated digest")?;
        let mut digest = [0_u8; DIGEST_LEN];
        digest.copy_from_slice(bytes);
        Ok(ShardDigest::from_bytes(digest))
    }

    pub(crate) fn meta(&mut self) -> Result<ChunkMeta, StorageError> {
        let bytes = self.take(
            ChunkMeta::LEN,
            "a frame carried a truncated chunk description",
        )?;
        let mut meta = [0_u8; ChunkMeta::LEN];
        meta.copy_from_slice(bytes);
        Ok(ChunkMeta::from_bytes(meta))
    }

    /// 段号与接收上限（取一段用的那两个数）。
    pub(crate) fn wide(&mut self) -> Result<(u16, u32), StorageError> {
        let bytes = self.take(6, "a chunk request carried a truncated range")?;
        let index = u16::from_be_bytes([bytes[0], bytes[1]]);
        let wide = u32::from_be_bytes([bytes[2], bytes[3], bytes[4], bytes[5]]);
        Ok((index, wide))
    }

    pub(crate) fn flag(&mut self) -> Result<bool, StorageError> {
        Ok(self.take(1, "a reply carried no flags")?[0] != 0)
    }

    pub(crate) fn proof(&mut self) -> Result<super::ShardProof, StorageError> {
        let bytes = self.take(
            DEVICE_LEN + SIGNATURE_LEN,
            "a frame carried a truncated signature",
        )?;
        let mut device = [0_u8; DEVICE_LEN];
        device.copy_from_slice(&bytes[..DEVICE_LEN]);
        let mut signature = [0_u8; SIGNATURE_LEN];
        signature.copy_from_slice(&bytes[DEVICE_LEN..]);
        Ok(super::ShardProof {
            device: DeviceId::from_bytes(device),
            signature,
        })
    }

    pub(crate) fn refusal(&mut self) -> Result<super::Refusal, StorageError> {
        let code = self.take(1, "a refusal carried no reason")?[0];
        super::Refusal::from_code(code).ok_or(malformed("unknown refusal reason"))
    }

    /// 剩下的全部字节（分片正文）。
    pub(crate) fn rest(&mut self) -> Vec<u8> {
        core::mem::take(&mut self.rest).to_vec()
    }

    /// 正文必须正好读完。
    pub(crate) fn done(&self, reason: &'static str) -> Result<(), StorageError> {
        if self.rest.is_empty() {
            Ok(())
        } else {
            Err(malformed(reason))
        }
    }
}
