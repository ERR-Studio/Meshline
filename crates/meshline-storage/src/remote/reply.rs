// SPDX-License-Identifier: GPL-3.0-or-later
//! 回执的形状、签名与编码：一条回执只在这里被构造一次。
//!
//! 签名覆盖的尾部跟着回执一起走：收下时签的是持久性声明，给段时签的是分段描述。对端因此不能
//! 把「还没落盘」改签成「已落盘」，也不能把第 2 段改签成第 3 段。

use super::frame::{self, ChunkMeta, Refusal, ShardFrame, ShardProof};
use crate::shard::ShardDigest;

/// 一条回执的内容；签名与编码在 [`ShardService::sign_reply`] 一处完成。
pub(super) enum Reply {
    /// 收下了；`durable` 是收件端对自己仓库的持久性声明。
    Stored(bool),
    Bytes {
        digest: ShardDigest,
        body: Vec<u8>,
    },
    Chunk {
        digest: ShardDigest,
        meta: ChunkMeta,
        body: Vec<u8>,
    },
    Absent,
    Corrupt,
    Refused(Refusal),
}

impl super::server::ShardService {
    /// 用自己的设备钥匙给回执签名；签不出来就不回（对端会按超时当成不可达）。
    pub(super) fn sign_reply(
        &self,
        request: &ShardFrame,
        digest: &ShardDigest,
        reply: Reply,
    ) -> Option<Vec<u8>> {
        let key = *request.key();
        let nonce = *request.nonce();
        let frame = match reply {
            Reply::Stored(durable) => {
                let proof = self.sign(
                    frame::KIND_STORED,
                    &key,
                    &nonce,
                    digest,
                    &[u8::from(durable)],
                )?;
                ShardFrame::Stored {
                    key,
                    nonce,
                    durable,
                    proof,
                }
            }
            Reply::Bytes { digest, body } => {
                let proof = self.sign(frame::KIND_BYTES, &key, &nonce, &digest, &[])?;
                ShardFrame::Bytes {
                    key,
                    nonce,
                    digest,
                    body,
                    proof,
                }
            }
            Reply::Chunk { digest, meta, body } => {
                let proof =
                    self.sign(frame::KIND_CHUNK, &key, &nonce, &digest, &meta.to_bytes())?;
                ShardFrame::Chunk {
                    key,
                    nonce,
                    digest,
                    meta,
                    body,
                    proof,
                }
            }
            Reply::Absent => ShardFrame::Absent {
                key,
                nonce,
                proof: self.sign(frame::KIND_ABSENT, &key, &nonce, digest, &[])?,
            },
            Reply::Corrupt => ShardFrame::Corrupt {
                key,
                nonce,
                proof: self.sign(frame::KIND_CORRUPT, &key, &nonce, digest, &[])?,
            },
            Reply::Refused(refusal) => ShardFrame::Refused {
                key,
                nonce,
                refusal,
                proof: self.sign(frame::KIND_REFUSED, &key, &nonce, digest, &[])?,
            },
        };
        frame.encode().ok()
    }

    fn sign(
        &self,
        kind: u8,
        key: &crate::store::ShardKey,
        nonce: &[u8; frame::NONCE_LEN],
        digest: &ShardDigest,
        extra: &[u8],
    ) -> Option<ShardProof> {
        self.auth
            .prove(&frame::transcript(kind, key, nonce, digest, extra))
            .ok()
    }
}
