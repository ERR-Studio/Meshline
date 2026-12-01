// SPDX-License-Identifier: GPL-3.0-or-later
//! 一次往返与回执的身份关。
//!
//! 预算是**整段往返**的：拨号、开流、写、等回执都算在里面。只掐回执的话，一个卡在拨号或写上
//! 的对端会让这次搬运永远等下去，重试与「不可达」都轮不到。
//!
//! 回执的身份关有两道：签名必须来自本端信任的那台设备，且签名覆盖的转写必须与**本端**的请求
//! 逐字节相符（用途、键、随机数、摘要、以及分段号之类的尾部）。

use meshline_core::NodeId;

use super::{
    client::RemoteShardStore,
    frame::{self, ShardFrame},
    policy::Counters,
};
use crate::{StorageError, shard::ShardDigest};

/// 一次往返的三种收场：等到回执、可以重试、不重试的错误。
enum Round {
    Waited(Option<Box<ShardFrame>>),
    Retry,
    Fatal,
}

impl RemoteShardStore {
    pub(super) async fn exchange_with(
        &self,
        node: &NodeId,
        request: &ShardFrame,
        reply_bytes: usize,
    ) -> Result<ShardFrame, StorageError> {
        if self.is_down(node) {
            Counters::bump(&self.counters.unreachable);
            return Err(StorageError::Unreachable {
                node: *node,
                attempts: 0,
            });
        }
        let payload = request.encode()?;
        if payload.len() > self.channel.max_payload() {
            return Err(StorageError::Store {
                reason: "the shard does not fit in one frame of this channel",
            });
        }
        let mut attempt = 0_u8;
        loop {
            attempt = attempt.saturating_add(1);
            let wait = self.pending.open(*request.nonce(), *node)?;
            let round = async {
                match self.channel.send(node, &payload).await {
                    Ok(_) => Round::Waited(wait.await.ok().map(Box::new)),
                    Err(error) if error.is_channel_failure() => Round::Retry,
                    Err(_) => Round::Fatal,
                }
            };
            // 往返两端都要算：请求发出去，回执再把一片字节带回来。取回时回执比请求大得多，
            // 只按请求大小定预算，慢链路上的取回会被判成失联。
            let budget = self.policy.budget_for(payload.len().max(reply_bytes));
            match tokio::time::timeout(budget, round).await {
                Ok(Round::Waited(Some(reply))) => return Ok(*reply),
                Ok(Round::Fatal) => {
                    self.pending.close(request.nonce());
                    return Err(StorageError::Store {
                        reason: "the channel refused the shard frame itself",
                    });
                }
                Ok(Round::Waited(None) | Round::Retry) | Err(_) => {}
            }
            self.pending.close(request.nonce());
            if attempt >= self.policy.attempts {
                Counters::bump(&self.counters.unreachable);
                self.mark_down(node);
                return Err(StorageError::Unreachable {
                    node: *node,
                    attempts: attempt,
                });
            }
            Counters::bump(&self.counters.retries);
        }
    }

    /// 回执的身份关：签名必须来自本端信任的那台设备，且只对得上这次请求。
    pub(super) async fn check_proof(
        &self,
        node: &NodeId,
        request: &ShardFrame,
        digest: &ShardDigest,
        reply: &ShardFrame,
    ) -> Result<(), StorageError> {
        if reply.key() != request.key() {
            return Err(StorageError::Frame {
                reason: "the reply names a different shard key",
            });
        }
        if reply.nonce() != request.nonce() {
            return Err(StorageError::Frame {
                reason: "the reply names a different request",
            });
        }
        let signed = frame::transcript(
            reply.kind(),
            reply.key(),
            reply.nonce(),
            digest,
            &reply.signed_tail(),
        );
        let standing = self.auth.standing(node, &signed, reply.proof()).await;
        if standing.is_trusted() {
            Ok(())
        } else {
            Counters::bump(&self.counters.untrusted);
            Err(StorageError::Untrusted {
                node: *node,
                reason: standing.reason(),
            })
        }
    }
}
