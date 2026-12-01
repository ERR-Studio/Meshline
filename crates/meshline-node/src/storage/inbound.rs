// SPDX-License-Identifier: GPL-3.0-or-later
//! 存储面的对端方向：接住对端推来的分片请求，把回执交回给等它的人。
//!
//! **分片服务不在分拣循环上**：请求被交给一个有界服务池（`SHARD_SERVING_WORKERS`），分拣循环
//! 立刻回去收下一条帧。一次慢写因此拖不住排在其后的消息投递——顺序由协议保证（分段带显式段号、
//! 回执带原请求的随机数），不由处理顺序保证。

use meshline_core::NodeId;
use meshline_storage::Counts;

use super::StoragePlane;

impl StoragePlane {
    /// 把一个入站分片请求交给服务池；返回 `false` 表示额度满了，这一条被丢掉（对端会重发）。
    pub fn dispatch_shard(&self, from: NodeId, payload: Vec<u8>) -> bool {
        match &self.server {
            Some(server) => server.dispatch(from, payload),
            None => false,
        }
    }

    /// 因为服务额度满了被丢掉的请求数。
    #[must_use]
    pub fn shed(&self) -> u64 {
        self.server.as_ref().map_or(0, |server| server.shed())
    }

    /// 把一条入站回执交给等它的那次请求。
    pub fn accept_reply(&self, from: NodeId, payload: &[u8]) {
        if let Some(remote) = &self.remote {
            remote.accept_reply(&from, payload);
        }
    }

    /// 远端搬运的计数。
    #[must_use]
    pub fn counts(&self) -> Option<Counts> {
        self.remote.as_ref().map(|remote| remote.counts())
    }
}
