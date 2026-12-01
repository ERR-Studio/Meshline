//! 请求端：一次搬一片。
//!
//! 三种失败在这里被分开对待，因为它们在读取路径上的含义完全不同：
//!
//! - **超时或链路故障** → 重试，按 [`RequestPolicy`] 的有界预算；用完了报
//!   [`StorageError::Unreachable`]，读取路径据此把这一片当成「此刻取不到」。
//! - **摘要不符** → 一次都不重试，报 [`StorageError::DigestMismatch`]。重试同一段错字节只会
//!   把一次损坏拖成几次损坏。
//! - **对端明确拒绝或身份不过关** → 不重试，报 [`StorageError::Refused`] /
//!   [`StorageError::Untrusted`]。
//!
//! 回执必须在返回任何字节之前通过两道关：签名属于本端信任的那台设备，且字节的摘要等于**请求
//! 方自己**给的期望值。对端因此无法用一段自洽的错误内容换取读取路径的信任。

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use meshline_core::NodeId;
use meshline_transport::Channel;

use super::{
    auth::PeerAuth,
    frame::{self, ShardFrame},
    pending::Pending,
    policy::{Counters, Counts, RequestPolicy},
};
use crate::{StorageError, shard::ShardDigest};

/// 一次往返的三种收场：等到回执、可以重试、不重试的错误。
enum Round {
    Waited(Option<ShardFrame>),
    Retry,
    Fatal,
}

/// 经一条 [`Channel`] 把分片放到别的节点、再从那里取回。
pub struct RemoteShardStore {
    pub(super) local: NodeId,
    pub(super) channel: Arc<dyn Channel>,
    pub(super) auth: Arc<dyn PeerAuth>,
    pub(super) pending: Pending,
    pub(super) policy: RequestPolicy,
    pub(super) counters: Counters,
    pub(super) serial: AtomicU64,
    pub(super) down: Mutex<BTreeMap<NodeId, Instant>>,
}

impl RemoteShardStore {
    /// 用本端标识、一条通道与一关身份校验装配。
    #[must_use]
    pub fn new(
        local: NodeId,
        channel: Arc<dyn Channel>,
        auth: Arc<dyn PeerAuth>,
        policy: RequestPolicy,
    ) -> Arc<Self> {
        Arc::new(Self {
            local,
            channel,
            auth,
            pending: Pending::new(),
            policy,
            counters: Counters::default(),
            serial: AtomicU64::new(0),
            down: Mutex::new(BTreeMap::new()),
        })
    }

    /// 计数快照。
    #[must_use]
    pub fn counts(&self) -> Counts {
        self.counters.snapshot()
    }

    /// 收下一条入站回执，交给等它的那次请求。节点服务循环调它。
    ///
    /// 解不出来的字节、以及对不上任何在途请求的回执都只是被丢掉并计数，不会影响别的请求。
    pub fn accept_reply(&self, from: &NodeId, payload: &[u8]) {
        let Ok(frame) = ShardFrame::decode(payload) else {
            Counters::bump(&self.counters.stray_replies);
            return;
        };
        if !frame.is_reply() || !self.pending.deliver(from, frame) {
            Counters::bump(&self.counters.stray_replies);
        }
    }

    /// 本次请求的随机数：本端标识前缀加一个只增不减的序号。
    ///
    /// 它只用来把回执对回自己的那次请求，所以可预测并不构成问题：重放一条旧回执需要先猜中同一
    /// 个随机数，而它要么对不上在途表、要么带着与期望不符的摘要。
    pub(super) fn next_nonce(&self) -> [u8; frame::NONCE_LEN] {
        let serial = self.serial.fetch_add(1, Ordering::Relaxed);
        let mut nonce = [0_u8; frame::NONCE_LEN];
        nonce[..8].copy_from_slice(&self.local.as_bytes()[..8]);
        nonce[8..].copy_from_slice(&serial.to_be_bytes());
        nonce
    }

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
            // 一次尝试的预算是**整段往返**：拨号、开流、写、等回执都算在里面。只掐回执的话，一个
            // 卡在拨号或写上的对端会让这次搬运永远等下去，重试与「不可达」都轮不到。
            let round = async {
                match self.channel.send(node, &payload).await {
                    Ok(_) => Round::Waited(wait.await.ok()),
                    Err(error) if error.is_channel_failure() => Round::Retry,
                    Err(_) => Round::Fatal,
                }
            };
            // 往返两端都要算：请求发出去，回执再把一片字节带回来。取回一片时回执比请求大得多，
            // 只按请求大小定预算，慢链路上的取回会被判成失联。
            let budget = self.policy.budget_for(payload.len().max(reply_bytes));
            match tokio::time::timeout(budget, round).await {
                Ok(Round::Waited(Some(reply))) => return Ok(reply),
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
        let signed = frame::transcript(reply.kind(), reply.key(), reply.nonce(), digest);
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
