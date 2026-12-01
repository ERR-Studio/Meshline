// SPDX-License-Identifier: GPL-3.0-or-later
//! 在途请求表：一次请求的随机数对一次回执。
//!
//! 回执由节点的服务循环交回来，它只带一个对端标识和一段字节。这里按随机数找回等它的人，
//! 并且核对回执确实来自那次请求的收件端——第三方节点替别人作答会被丢掉。表有上界：一台
//! 不停发请求的节点不能靠「没人回」把表撑爆。

use std::collections::BTreeMap;
use std::sync::Mutex;

use meshline_core::NodeId;
use tokio::sync::oneshot;

use super::frame::{NONCE_LEN, ShardFrame};
use crate::StorageError;

/// 同时最多有多少次请求在等回执。
pub(crate) const MAX_OUTSTANDING: usize = 256;

struct Waiter {
    peer: NodeId,
    reply: oneshot::Sender<ShardFrame>,
}

/// 在途请求表。
pub(crate) struct Pending {
    slots: Mutex<BTreeMap<[u8; NONCE_LEN], Waiter>>,
}

impl Pending {
    pub(crate) fn new() -> Self {
        Self {
            slots: Mutex::new(BTreeMap::new()),
        }
    }

    /// 登记一次请求。表满时返回错误，而不是挤掉别人还在等的回执。
    pub(crate) fn open(
        &self,
        nonce: [u8; NONCE_LEN],
        peer: NodeId,
    ) -> Result<oneshot::Receiver<ShardFrame>, StorageError> {
        let mut slots = self.lock()?;
        if slots.len() >= MAX_OUTSTANDING {
            return Err(StorageError::Store {
                reason: "too many shard requests are already waiting for a peer",
            });
        }
        let (reply, wait) = oneshot::channel();
        slots.insert(nonce, Waiter { peer, reply });
        Ok(wait)
    }

    /// 放弃一次请求（超时或发不出去）。之后再来的回执会被当成无主的。
    pub(crate) fn close(&self, nonce: &[u8; NONCE_LEN]) {
        if let Ok(mut slots) = self.slots.lock() {
            slots.remove(nonce);
        }
    }

    /// 把一条回执交给等它的人；对不上任何人时返回 `false`。
    pub(crate) fn deliver(&self, from: &NodeId, frame: ShardFrame) -> bool {
        let nonce = *frame.nonce();
        let waiter = {
            let Ok(mut slots) = self.slots.lock() else {
                return false;
            };
            let Some(entry) = slots.get(&nonce) else {
                return false;
            };
            if entry.peer != *from {
                // 别人替它作答：条子留着，等真正的那一方，或者等超时。
                return false;
            }
            match slots.remove(&nonce) {
                Some(entry) => entry,
                None => return false,
            }
        };
        waiter.reply.send(frame).is_ok()
    }

    fn lock(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, BTreeMap<[u8; NONCE_LEN], Waiter>>, StorageError> {
        self.slots.lock().map_err(|_| StorageError::Internal {
            reason: "the pending request table lock is poisoned",
        })
    }
}

impl Default for Pending {
    fn default() -> Self {
        Self::new()
    }
}
