// SPDX-License-Identifier: GPL-3.0-or-later
//! 跨帧搬运：一片比链路单帧上限大时，分几段走。
//!
//! 存放是「逐段送、最后提交」：每一段都带（段号、段数、整片字节数），对端回一条「收下了」；
//! 段全部到齐之后，客户端发一条提交帧，对端才核对整片摘要并落盘。**顺序**是这条协议自带的：
//! 客户端一段一段地发、每段等到回执才发下一段，所以同一片的段在收件端按 0…count-1 的顺序到达；
//! 收件端的拼装也按键与段号记，同片两段谁先到都不影响结果。
//!
//! 取回时反过来：客户端按段号逐个去要，每一段都单独一次往返，所以回执不会缠在一起；段号、
//! 段数与整片长度每一个都在对方的签名里，改一个字节签名就对不上。拼装有一个上限（清单声明的
//! 整片大小，或协议的单片上限），超过它就不再加字节——一段谎报长度的段不能把内存吃光。

use meshline_core::NodeId;

use super::{
    client::RemoteShardStore,
    frame::{self, ChunkMeta, KIND_CHUNK, KIND_COMMIT, KIND_GET_CHUNK, KIND_PUT_CHUNK, ShardFrame},
    policy::Counters,
};
use crate::{MAX_SHARD_BYTES, StorageError, shard::ShardDigest, store::ShardKey};

impl RemoteShardStore {
    /// 分段存放一整片，返回对端的持久性声明（来自提交帧的回执）。
    pub(super) async fn put_chunked(
        &self,
        node: &NodeId,
        key: &ShardKey,
        bytes: &[u8],
        digest: ShardDigest,
        limit: usize,
    ) -> Result<bool, StorageError> {
        let count =
            u16::try_from(bytes.len().div_ceil(limit)).map_err(|_| StorageError::Store {
                reason: "the shard needs more chunks than a 16-bit chunk index allows",
            })?;
        let total = u32::try_from(bytes.len()).map_err(|_| StorageError::Store {
            reason: "the shard is larger than a 32-bit length allows",
        })?;
        for index in 0..count {
            let start = usize::from(index) * limit;
            let end = (start + limit).min(bytes.len());
            let meta = ChunkMeta::new(index, count, total);
            let nonce = self.next_nonce();
            let proof = self.auth.prove(&frame::transcript(
                KIND_PUT_CHUNK,
                key,
                &nonce,
                &digest,
                &meta.to_bytes(),
            ))?;
            let request = ShardFrame::PutChunk {
                key: *key,
                nonce,
                digest,
                meta,
                body: bytes[start..end].to_vec(),
                proof,
            };
            let reply = self.exchange_with(node, &request, end - start).await?;
            self.check_proof(node, &request, &digest, &reply).await?;
            // 段回执里的持久性一定是假：整片还没齐，更没落盘。
            self.expect_stored(node, key, &reply)?;
        }
        let meta = ChunkMeta::new(0, count, total);
        let nonce = self.next_nonce();
        let proof = self.auth.prove(&frame::transcript(
            KIND_COMMIT,
            key,
            &nonce,
            &digest,
            &meta.to_bytes(),
        ))?;
        let request = ShardFrame::Commit {
            key: *key,
            nonce,
            digest,
            meta,
            proof,
        };
        let reply = self.exchange_with(node, &request, 0).await?;
        self.check_proof(node, &request, &digest, &reply).await?;
        self.expect_stored(node, key, &reply)
    }

    /// 分段取回一整片；缺片给 `Ok(None)`，任何不一致都是错误而不是「差不多」。
    pub(super) async fn get_chunked(
        &self,
        node: &NodeId,
        key: &ShardKey,
        expected: ShardDigest,
        shard_bytes: usize,
        limit: usize,
    ) -> Result<Option<Vec<u8>>, StorageError> {
        let cap = if shard_bytes == 0 {
            MAX_SHARD_BYTES
        } else {
            shard_bytes
        };
        let max_body = u32::try_from(limit).unwrap_or(u32::MAX);
        let mut out: Vec<u8> = Vec::with_capacity(cap.min(64 * 1024));
        let mut count: Option<u16> = None;
        let mut total: Option<u32> = None;
        let mut index = 0_u16;
        loop {
            let nonce = self.next_nonce();
            let mut tail = Vec::with_capacity(6);
            tail.extend_from_slice(&index.to_be_bytes());
            tail.extend_from_slice(&max_body.to_be_bytes());
            let proof = self.auth.prove(&frame::transcript(
                KIND_GET_CHUNK,
                key,
                &nonce,
                &expected,
                &tail,
            ))?;
            let request = ShardFrame::GetChunk {
                key: *key,
                nonce,
                digest: expected,
                index,
                max_body,
                proof,
            };
            let reply = self.exchange_with(node, &request, limit).await?;
            self.check_proof(node, &request, &expected, &reply).await?;
            let (meta, body) = match reply {
                ShardFrame::Chunk { meta, body, .. } => (meta, body),
                ShardFrame::Absent { .. } => return Ok(None),
                ShardFrame::Corrupt { .. } => {
                    Counters::bump(&self.counters.corrupt);
                    return Err(StorageError::DigestMismatch { index: key.index });
                }
                ShardFrame::Refused { refusal, .. } => return Err(self.refused(node, refusal)),
                _ => {
                    return Err(StorageError::Frame {
                        reason: "the peer answered a chunk request with the wrong reply",
                    });
                }
            };
            if meta.index != index || !meta.is_consistent() {
                return Err(StorageError::Frame {
                    reason: "the peer sent a different chunk than the one asked for",
                });
            }
            if *count.get_or_insert(meta.count) != meta.count
                || *total.get_or_insert(meta.total) != meta.total
            {
                return Err(StorageError::Frame {
                    reason: "the chunk description changed mid-transfer",
                });
            }
            if shard_bytes != 0 && meta.total as usize != shard_bytes {
                return Err(StorageError::Frame {
                    reason: "the peer's shard size disagrees with the manifest",
                });
            }
            if out.len() + body.len() > cap {
                return Err(StorageError::Frame {
                    reason: "the chunks add up to more than the declared size",
                });
            }
            out.extend_from_slice(&body);
            index += 1;
            if index == meta.count {
                break;
            }
        }
        let total = total.unwrap_or(0) as usize;
        if out.len() != total {
            return Err(StorageError::Frame {
                reason: "the chunks add up to a different size than declared",
            });
        }
        if !expected.matches(&out) {
            Counters::bump(&self.counters.corrupt);
            return Err(StorageError::DigestMismatch { index: key.index });
        }
        let _ = KIND_CHUNK;
        Ok(Some(out))
    }
}
