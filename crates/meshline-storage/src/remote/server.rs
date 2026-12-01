// SPDX-License-Identifier: GPL-3.0-or-later
//! 收件端：把一条入站分片帧变成一条回执。
//!
//! 这里没有匿名入口：先验设备签名，再判身份，然后才碰字节。顺序是有意的——配额、键与正文都
//! 属于「已经证明了自己是谁」之后才谈的事。
//!
//! **分片按所有者分名字空间**：本端把对端送来的分片记在**那个对端**名下，而不是一个共享的名字
//! 空间里。寻址键里的对象标识来自发送端，两台诚实节点完全可能算出同一个标识；共享名字空间的话，
//! 后写的会覆盖先写的，先写者的读取就变成一次无端的摘要不符。同一所有者对同一个键送来的字节也
//! 必须是同一份：已经在那个位置上的字节不同时明确拒绝，不做静默替换。
//!
//! **一片可以分几帧来**：超过链路单帧上限的一片由发送端切段，收件端按段号拼装
//! （[`super::assembly`]），最后一条「提交」帧上核对整片摘要、再落盘。回执里的 `durable` 只在
//! 这一刻之后才可能为真——它是收件端仓库自己的回答，不是一句客套。
//!
//! 删除请求一律拒绝（`C-MSG-4`：不做服务端撤回与远程擦除）。协议保留这个用途，是为了让对端
//! 拿到一个明确的「不做」，而不是一个沉默的超时。

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use meshline_core::NodeId;

use super::{
    assembly::Assemblies,
    auth::PeerAuth,
    frame::{self, Refusal, ShardFrame},
    quota::{QuotaConfig, QuotaLedger},
    reply::Reply,
};
use crate::{
    StorageError,
    shard::ShardDigest,
    store::{ShardKey, ShardStore},
};

/// 一台节点对外提供分片承接的那一面。
pub struct ShardService {
    pub(super) store: Arc<dyn ShardStore>,
    pub(super) auth: Arc<dyn PeerAuth>,
    pub(super) assemblies: Assemblies,
    pub(super) quota: QuotaLedger,
    /// 每个对端一把锁：对齐账本、判准入、落盘这三步对一个对端是原子的。
    ///
    /// 不这样的话，两条并发的存放会各自「按盘上事实对齐」——而盘上还没有对方那一片——于是两份
    /// 都通过准入，最后盘上超了预算。
    pub(super) peers: Mutex<BTreeMap<NodeId, Arc<tokio::sync::Mutex<()>>>>,
    serving: bool,
}

impl ShardService {
    /// 用本端分片仓库、身份关与配额装配；`serving` 取自配置里的存储角色。
    ///
    /// 不承接分片的节点也回话，只是回一条明确的拒绝：沉默会被对端当成「这个节点连不上」，
    /// 而这里的事实是「这个节点没有这项职责」。
    #[must_use]
    pub fn new(
        store: Arc<dyn ShardStore>,
        auth: Arc<dyn PeerAuth>,
        quota: QuotaConfig,
        serving: bool,
    ) -> Self {
        Self {
            store,
            auth,
            assemblies: Assemblies::new(),
            quota: QuotaLedger::new(quota),
            peers: Mutex::new(BTreeMap::new()),
            serving,
        }
    }

    /// 这个服务是否对外承接分片。
    #[must_use]
    pub const fn is_serving(&self) -> bool {
        self.serving
    }

    /// 某个对端在本端已经占了多少字节。
    #[must_use]
    pub fn used_bytes(&self, peer: &NodeId) -> u64 {
        self.quota
            .used(peer)
            .max(self.store.held(peer).map_or(0, |held| held.bytes))
    }

    /// 处理一条入站帧，返回要回给它的字节。
    ///
    /// 解码失败、或这本身是一条回执时返回 `None`：不该回应答的一律不回应答，免得被当成放大器。
    pub async fn handle(&self, from: &NodeId, payload: &[u8]) -> Option<Vec<u8>> {
        let request = ShardFrame::decode(payload).ok()?;
        if request.is_reply() {
            return None;
        }
        if !self.serving {
            let digest = request.digest().unwrap_or_else(frame::no_digest);
            return self.sign_reply(&request, &digest, Reply::Refused(Refusal::Unavailable));
        }
        let digest = request.digest().unwrap_or_else(frame::no_digest);
        let signed = frame::transcript(
            request.kind(),
            request.key(),
            request.nonce(),
            &digest,
            &request.signed_tail(),
        );
        if !self
            .auth
            .standing(from, &signed, request.proof())
            .await
            .is_trusted()
        {
            return self.sign_reply(&request, &digest, Reply::Refused(Refusal::Untrusted));
        }
        let body = match &request {
            ShardFrame::Put {
                key, digest, body, ..
            } => self.store_put(from, key, digest, body).await,
            ShardFrame::PutChunk {
                key, meta, body, ..
            } => match self.assemblies.accept(from, key, *meta, body) {
                // 这一段收下了，但整片还没齐、也还没落盘：此刻它并不持久。
                Ok(()) => Reply::Stored(false),
                Err(refusal) => Reply::Refused(refusal),
            },
            ShardFrame::Commit {
                key, digest, meta, ..
            } => self.commit(from, key, *digest, *meta).await,
            ShardFrame::Get { key, digest, .. } => self.serve_get(from, key, *digest).await,
            ShardFrame::GetChunk {
                key,
                digest,
                index,
                max_body,
                ..
            } => {
                self.serve_chunk(from, key, *digest, *index, *max_body)
                    .await
            }
            ShardFrame::Delete { .. } => Reply::Refused(Refusal::EraseForbidden),
            _ => return None,
        };
        self.sign_reply(&request, &digest, body)
    }

    /// 取这个对端的锁（没有就建一把），键表的条目在最后一个持有者离开时回收。
    async fn serve_get(&self, owner: &NodeId, key: &ShardKey, digest: ShardDigest) -> Reply {
        match self.store.get(owner, key, digest, 0).await {
            Ok(Some(bytes)) => Reply::Bytes {
                digest: ShardDigest::of(&bytes),
                body: bytes,
            },
            Ok(None) => Reply::Absent,
            Err(StorageError::DigestMismatch { .. }) => Reply::Corrupt,
            Err(_) => Reply::Refused(Refusal::Unavailable),
        }
    }

    /// 本端仓库自己回答的持久性。
    pub(super) fn survives(&self) -> bool {
        self.store.survives_power_loss()
    }
}
