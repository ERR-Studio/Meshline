// SPDX-License-Identifier: GPL-3.0-or-later
//! 帧的编码：一帧进，一帧出，长度前缀必须与正文相符。

use super::{
    HEAD_LEN, OVERHEAD,
    codec::MAX_FRAME,
    kind::ShardProof,
    malformed,
    shape::ShardFrame,
    wire::{VERSION, key_bytes},
};
use crate::StorageError;

fn write_proof(out: &mut Vec<u8>, proof: &ShardProof) {
    out.extend_from_slice(proof.device.as_bytes());
    out.extend_from_slice(&proof.signature);
}

impl ShardFrame {
    /// 编成一帧。
    ///
    /// # Errors
    ///
    /// 分片字节超过一帧的预算时返回错误：超界要在本端拒绝，而不是让对方去处理一个它无法安全
    /// 分配的长度。
    pub fn encode(&self) -> Result<Vec<u8>, StorageError> {
        let mut body = Vec::with_capacity(OVERHEAD);
        body.extend_from_slice(&key_bytes(self.key()));
        body.extend_from_slice(self.nonce());
        if let Some(digest) = self.digest() {
            body.extend_from_slice(digest.as_bytes());
        }
        if let Some(refusal) = self.refusal() {
            body.push(refusal.code());
        }
        if let Some(meta) = self.meta() {
            body.extend_from_slice(&meta.to_bytes());
        }
        if let Self::GetChunk {
            index, max_body, ..
        } = self
        {
            body.extend_from_slice(&index.to_be_bytes());
            body.extend_from_slice(&max_body.to_be_bytes());
        }
        if let Self::Stored { durable, .. } = self {
            body.push(u8::from(*durable));
        }
        write_proof(&mut body, self.proof());
        body.extend_from_slice(self.body());

        if HEAD_LEN + body.len() > MAX_FRAME {
            return Err(malformed("the shard is too large for one frame"));
        }
        let len = u32::try_from(body.len()).map_err(|_| malformed("the shard is too large"))?;
        let mut out = Vec::with_capacity(HEAD_LEN + body.len());
        out.extend_from_slice(&[self.kind(), VERSION]);
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(&body);
        Ok(out)
    }
}
