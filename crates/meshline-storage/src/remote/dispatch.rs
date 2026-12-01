// SPDX-License-Identifier: GPL-3.0-or-later
//! `ShardStore` 的远端实现：把「放一片」「取一片」翻成请求/回执往返。
//!
//! 回执的含义在这里被逐个钉死：`Stored` 是收下（并附一句「是否已落盘」的声明），`Bytes` 要过
//! 摘要，`Absent` 是缺片，`Corrupt` 是损坏，`Refused` 是对端的拒绝。别的回执一律按协议违规
//! 处理，不猜。
//!
//! 一片装不进一帧时改走分段搬运（[`super::chunked`]）：装得下就走整片一帧的快路径，省掉一次
//! 往返与一次拼装。

use async_trait::async_trait;
use meshline_core::NodeId;

use super::{
    client::RemoteShardStore,
    frame::{self, KIND_GET, KIND_PUT, ShardFrame},
    policy::Counters,
};
use crate::{
    StorageError,
    shard::ShardDigest,
    store::{ShardKey, ShardStore},
};

impl RemoteShardStore {
    pub(super) fn refused(&self, node: &NodeId, refusal: frame::Refusal) -> StorageError {
        Counters::bump(&self.counters.refused);
        StorageError::Refused {
            node: *node,
            reason: refusal.reason(),
        }
    }
}

#[async_trait]
impl ShardStore for RemoteShardStore {
    async fn put(&self, node: &NodeId, key: &ShardKey, bytes: &[u8]) -> Result<(), StorageError> {
        Counters::bump(&self.counters.puts);
        let digest = ShardDigest::of(bytes);
        let limit = self.body_limit();
        let durable = if bytes.len() <= limit {
            let nonce = self.next_nonce();
            let proof = self
                .auth
                .prove(&frame::transcript(KIND_PUT, key, &nonce, &digest, &[]))?;
            let request = ShardFrame::Put {
                key: *key,
                nonce,
                digest,
                body: bytes.to_vec(),
                proof,
            };
            // 存放的回执是定长的，往返预算按发出去的这一片算。
            let reply = self.exchange_with(node, &request, bytes.len()).await?;
            self.check_proof(node, &request, &digest, &reply).await?;
            self.expect_stored(node, key, &reply)?
        } else {
            self.put_chunked(node, key, bytes, digest, limit).await?
        };
        // 对端签下的持久性声明只对**这一片**有效，记在键上。
        self.record_durable(node, key, durable);
        Ok(())
    }

    async fn get(
        &self,
        node: &NodeId,
        key: &ShardKey,
        expected: ShardDigest,
        shard_bytes: usize,
    ) -> Result<Option<Vec<u8>>, StorageError> {
        Counters::bump(&self.counters.gets);
        let limit = self.body_limit();
        if shard_bytes > limit {
            return self
                .get_chunked(node, key, expected, shard_bytes, limit)
                .await;
        }
        let nonce = self.next_nonce();
        let proof = self
            .auth
            .prove(&frame::transcript(KIND_GET, key, &nonce, &expected, &[]))?;
        let request = ShardFrame::Get {
            key: *key,
            nonce,
            digest: expected,
            proof,
        };
        // 取回的是一次回执，回执里带着整片：预算按**这一片**的大小算，而不是按几百字节的请求。
        let reply = self.exchange_with(node, &request, shard_bytes).await?;
        self.check_proof(node, &request, &expected, &reply).await?;
        match reply {
            ShardFrame::Bytes { body, .. } => {
                if expected.matches(&body) {
                    Ok(Some(body))
                } else {
                    Counters::bump(&self.counters.corrupt);
                    Err(StorageError::DigestMismatch { index: key.index })
                }
            }
            ShardFrame::Absent { .. } => Ok(None),
            ShardFrame::Corrupt { .. } => {
                Counters::bump(&self.counters.corrupt);
                Err(StorageError::DigestMismatch { index: key.index })
            }
            ShardFrame::Refused { refusal, .. } => Err(self.refused(node, refusal)),
            _ => Err(StorageError::Frame {
                reason: "the peer answered a get with the wrong reply",
            }),
        }
    }

    /// 远端仓库永远**不**替对端回答自己仓库的重启问题：这个问题只有对端的 `Stored` 回执才答得
    /// 上来，而那是逐片记录的（[`ShardStore::holds_durably`]），不是整条链路的属性。
    fn survives_power_loss(&self) -> bool {
        false
    }

    fn holds_durably(&self, node: &NodeId, key: &ShardKey) -> bool {
        self.durable
            .lock()
            .map(|set| set.contains(&(*node, *key)))
            .unwrap_or(false)
    }
}
