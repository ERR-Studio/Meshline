// SPDX-License-Identifier: GPL-3.0-or-later
//! 收下分片：查重、对齐账本、判准入、落盘。
//!
//! 一个对端的这四步是一段临界区：账本按盘上事实对齐，而盘上还没有对方那一片——不对齐好，两条
//! 并发的存放会都看到空位、都通过准入，最后盘上超了预算。锁按对端分，所以不同对端照样并行。
//!
//! 提交（分段拼好的整片）是幂等的：一次提交的回执丢了、对端重发同一条提交帧时，那一片**已经**
//! 在仓库里了，这里按「收下了」回答，而不是把一个已经成功的写入报成格式错误。

use std::sync::Arc;

use meshline_core::NodeId;

use super::{
    frame::{ChunkMeta, Refusal},
    reply::Reply,
    server::ShardService,
};
use crate::{StorageError, shard::ShardDigest, store::ShardKey};

impl ShardService {
    pub(super) fn peer_lock(&self, peer: &NodeId) -> Option<Arc<tokio::sync::Mutex<()>>> {
        let mut peers = self.peers.lock().ok()?;
        Some(Arc::clone(peers.entry(*peer).or_default()))
    }

    fn release_peer(&self, peer: &NodeId, lock: &Arc<tokio::sync::Mutex<()>>) {
        let Ok(mut peers) = self.peers.lock() else {
            return;
        };
        // 同 [`super::server::ShardService::release_key`]：判定与移除在同一把表锁里，否则刚克隆
        // 走这把锁的人会和下一个新建锁的人同时进临界区。
        let lone = peers
            .get(peer)
            .is_some_and(|entry| Arc::ptr_eq(entry, lock))
            && Arc::strong_count(lock) <= 2;
        if lone {
            peers.remove(peer);
        }
    }

    /// 收下一整片。
    ///
    /// 一个对端的「查重、对齐账本、判准入、落盘」是一段临界区：并发进来只会互相看不见对方还没
    /// 落盘的那一片。
    pub(super) async fn store_put(
        &self,
        from: &NodeId,
        key: &ShardKey,
        digest: &ShardDigest,
        body: &[u8],
    ) -> Reply {
        let Some(lock) = self.peer_lock(from) else {
            return Reply::Refused(Refusal::Unavailable);
        };
        let reply = {
            let _held = lock.lock().await;
            self.store_put_locked(from, key, digest, body).await
        };
        self.release_peer(from, &lock);
        reply
    }

    async fn store_put_locked(
        &self,
        from: &NodeId,
        key: &ShardKey,
        digest: &ShardDigest,
        body: &[u8],
    ) -> Reply {
        if !digest.matches(body) {
            // 发送方报的摘要与它自己的字节不符：不是本端的错，也不能把这段字节存进来。
            return Reply::Corrupt;
        }
        // 同一个所有者重发同一片是幂等的；同一位置上的字节不同，则既不覆盖也不接受。
        match self.store.get(from, key, *digest, body.len()).await {
            Ok(Some(_)) => return Reply::Stored(self.survives()),
            Err(StorageError::DigestMismatch { .. }) => return Reply::Refused(Refusal::Conflict),
            _ => {}
        }
        // 账本先按仓库里的事实对齐，再记这一片：重启不会把别人的预算还回去。
        self.quota.reconcile(from, self.store.held(from));
        if self.quota.admit(from, key, body.len()).is_err() {
            return Reply::Refused(Refusal::Quota);
        }
        match self.store.put(from, key, body).await {
            Ok(()) => Reply::Stored(self.survives()),
            Err(_) => Reply::Refused(Refusal::Unavailable),
        }
    }

    /// 拼好的整片：核对摘要，然后按一整片收下。
    ///
    /// 整条提交路径（查重、拼装、落盘）都在这个对端的临界区里，所以重复提交只有两种下场：第一
    /// 条还在写时它排在后面等，写完之后查重命中、答「收下了」；或者它先到、第一条排在后面等。
    /// 两种都不会被报成格式错误——一次已经成功的写入不该因为回执丢了而失败。
    pub(super) async fn commit(
        &self,
        from: &NodeId,
        key: &ShardKey,
        digest: ShardDigest,
        meta: ChunkMeta,
    ) -> Reply {
        let Some(lock) = self.peer_lock(from) else {
            return Reply::Refused(Refusal::Unavailable);
        };
        let reply = {
            let _held = lock.lock().await;
            self.commit_locked(from, key, digest, meta).await
        };
        self.release_peer(from, &lock);
        reply
    }

    async fn commit_locked(
        &self,
        from: &NodeId,
        key: &ShardKey,
        digest: ShardDigest,
        meta: ChunkMeta,
    ) -> Reply {
        match self.store.get(from, key, digest, 0).await {
            Ok(Some(_)) => return Reply::Stored(self.survives()),
            Err(StorageError::DigestMismatch { .. }) => return Reply::Refused(Refusal::Conflict),
            _ => {}
        }
        match self.assemblies.commit(from, key, meta) {
            Ok(bytes) => self.store_put_locked(from, key, &digest, &bytes).await,
            Err(refusal) => Reply::Refused(refusal),
        }
    }
}
