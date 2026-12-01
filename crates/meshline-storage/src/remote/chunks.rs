// SPDX-License-Identifier: GPL-3.0-or-later
//! 取回一片的某一段。
//!
//! 段宽由请求方给的接收上限与本端一帧的容量共同决定，取小的那个：对方接不下的帧发出去只会被
//! 链路拒绝，而本端自己装不下的帧根本编不出来。段数、整片长度都随着这一段一起回，且都在签名
//! 覆盖的范围里，所以对方可以拿它跟自己清单里的长度核对。

use meshline_core::NodeId;

use super::{
    frame::{self, ChunkMeta, Refusal},
    reply::Reply,
    server::ShardService,
};
use crate::{StorageError, shard::ShardDigest, store::ShardKey};

impl ShardService {
    /// 给出一片的第 `index` 段；段宽按请求方报的接收上限压到本端一帧装得下的宽度。
    pub(super) async fn serve_chunk(
        &self,
        owner: &NodeId,
        key: &ShardKey,
        digest: ShardDigest,
        index: u16,
        max_body: u32,
    ) -> Reply {
        let bytes = match self.store.get(owner, key, digest, 0).await {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return Reply::Absent,
            Err(StorageError::DigestMismatch { .. }) => return Reply::Corrupt,
            Err(_) => return Reply::Refused(Refusal::Unavailable),
        };
        let Ok(total) = u32::try_from(bytes.len()) else {
            return Reply::Refused(Refusal::Malformed);
        };
        let step = usize::try_from(max_body)
            .unwrap_or(usize::MAX)
            .clamp(1, frame::chunk_body());
        let count = u16::try_from(bytes.len().div_ceil(step).max(1)).unwrap_or(u16::MAX);
        if index >= count {
            return Reply::Refused(Refusal::Malformed);
        }
        let start = usize::from(index) * step;
        let end = (start + step).min(bytes.len());
        Reply::Chunk {
            digest,
            meta: ChunkMeta::new(index, count, total),
            body: bytes[start..end].to_vec(),
        }
    }
}
