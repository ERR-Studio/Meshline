//! `ShardStore` 的远端实现：把「放一片」「取一片」翻成一次请求/回执往返。
//!
//! 回执的含义在这里被逐个钉死：`Stored` 是收下，`Bytes` 要过摘要，`Absent` 是缺片，
//! `Corrupt` 是损坏，`Refused` 是对端的拒绝。别的回执一律按协议违规处理，不猜。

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
    fn refused(&self, node: &NodeId, refusal: frame::Refusal) -> StorageError {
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
        let nonce = self.next_nonce();
        let proof = self
            .auth
            .prove(&frame::transcript(KIND_PUT, key, &nonce, &digest))?;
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
        match reply {
            ShardFrame::Stored { .. } => Ok(()),
            ShardFrame::Refused { refusal, .. } => Err(self.refused(node, refusal)),
            ShardFrame::Corrupt { .. } => Err(StorageError::DigestMismatch { index: key.index }),
            _ => Err(StorageError::Frame {
                reason: "the peer answered a put with the wrong reply",
            }),
        }
    }

    async fn get(
        &self,
        node: &NodeId,
        key: &ShardKey,
        expected: ShardDigest,
        shard_bytes: usize,
    ) -> Result<Option<Vec<u8>>, StorageError> {
        Counters::bump(&self.counters.gets);
        let nonce = self.next_nonce();
        let proof = self
            .auth
            .prove(&frame::transcript(KIND_GET, key, &nonce, &expected))?;
        let request = ShardFrame::Get {
            key: *key,
            nonce,
            digest: expected,
            proof,
        };
        // 取回的是一次回执，回执里带着整片：预算按**这一片**的大小算，而不是按几百字节的请求。
        // 回执里带着整片：预算按**这一片**的大小算，而不是按几百字节的请求。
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
}
