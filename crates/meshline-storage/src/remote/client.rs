// SPDX-License-Identifier: GPL-3.0-or-later
//! 请求端：一片一片地经一条 [`Channel`] 把分片放到别的节点、再从那里取回。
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
//!
//! 一片超过链路单帧上限时，搬运分几帧走（[`super::chunked`]）。对端在「收下了」回执里签下的
//! 持久性声明被记在这里：它是 [`ShardStore::holds_durably`] 对远端分片的唯一依据。

use std::collections::BTreeMap;
use std::collections::BTreeSet;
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
use crate::store::ShardKey;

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
    /// 对端签下过「这一片在我的盘上」的键。
    pub(super) durable: Mutex<BTreeSet<(NodeId, ShardKey)>>,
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
            durable: Mutex::new(BTreeSet::new()),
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

    /// 一段分片在一条链路上能占的正文预算。
    ///
    /// 取通道单帧上限与协议上限的较小者，再扣掉帧的定长开销与分段描述。小于一字节的链路没有
    /// 意义，所以下限是一。
    pub(super) fn body_limit(&self) -> usize {
        let frame_limit = self.channel.max_payload().min(frame::MAX_FRAME);
        frame_limit
            .saturating_sub(frame::OVERHEAD + frame::ChunkMeta::LEN)
            .max(1)
    }

    /// 记下对端对某一片的持久性声明。
    pub(super) fn record_durable(&self, node: &NodeId, key: &ShardKey, durable: bool) {
        let Ok(mut set) = self.durable.lock() else {
            return;
        };
        if durable {
            set.insert((*node, *key));
        } else {
            set.remove(&(*node, *key));
        }
    }

    /// 一条入站回执是不是「收下了」；不是就换成对应的错误。
    pub(super) fn expect_stored(
        &self,
        node: &NodeId,
        key: &ShardKey,
        reply: &ShardFrame,
    ) -> Result<bool, crate::StorageError> {
        match reply {
            ShardFrame::Stored { durable, .. } => Ok(*durable),
            ShardFrame::Refused { refusal, .. } => Err(self.refused(node, *refusal)),
            ShardFrame::Corrupt { .. } => {
                Err(crate::StorageError::DigestMismatch { index: key.index })
            }
            _ => Err(crate::StorageError::Frame {
                reason: "the peer answered a put with the wrong reply",
            }),
        }
    }
}
