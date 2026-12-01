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
//! 删除请求一律拒绝（`C-MSG-4`：不做服务端撤回与远程擦除）。协议保留这个用途，是为了让对端
//! 拿到一个明确的「不做」，而不是一个沉默的超时。

use std::sync::Arc;

use meshline_core::NodeId;

use super::{
    auth::PeerAuth,
    frame::{
        self, KIND_ABSENT, KIND_BYTES, KIND_CORRUPT, KIND_REFUSED, KIND_STORED, Refusal, ShardFrame,
    },
    quota::{QuotaConfig, QuotaLedger},
};
use crate::{
    StorageError,
    shard::ShardDigest,
    store::{ShardKey, ShardStore},
};

/// 一条回执的内容；签名与编码在 [`ShardService::sign_reply`] 一处完成。
enum Reply {
    Stored,
    Bytes { digest: ShardDigest, body: Vec<u8> },
    Absent,
    Corrupt,
    Refused(Refusal),
}

impl Reply {
    const fn kind(&self) -> u8 {
        match self {
            Self::Stored => KIND_STORED,
            Self::Bytes { .. } => KIND_BYTES,
            Self::Absent => KIND_ABSENT,
            Self::Corrupt => KIND_CORRUPT,
            Self::Refused(_) => KIND_REFUSED,
        }
    }
}

/// 一台节点对外提供分片承接的那一面。
pub struct ShardService {
    store: Arc<dyn ShardStore>,
    auth: Arc<dyn PeerAuth>,
    quota: QuotaLedger,
}

impl ShardService {
    /// 用本端分片仓库、身份关与配额装配。
    #[must_use]
    pub fn new(store: Arc<dyn ShardStore>, auth: Arc<dyn PeerAuth>, quota: QuotaConfig) -> Self {
        Self {
            store,
            auth,
            quota: QuotaLedger::new(quota),
        }
    }

    /// 某个对端在本端已经占了多少字节。
    #[must_use]
    pub fn used_bytes(&self, peer: &NodeId) -> u64 {
        self.quota.used(peer)
    }

    /// 处理一条入站帧，返回要回给它的字节。
    ///
    /// 解码失败、或这本身是一条回执时返回 `None`：不该回应答的一律不回应答，免得被当成放大器。
    pub async fn handle(&self, from: &NodeId, payload: &[u8]) -> Option<Vec<u8>> {
        let request = ShardFrame::decode(payload).ok()?;
        if request.is_reply() {
            return None;
        }
        let digest = request.digest().unwrap_or_else(frame::no_digest);
        let signed = frame::transcript(request.kind(), request.key(), request.nonce(), &digest);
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
            ShardFrame::Get { key, digest, .. } => self.serve_get(from, key, *digest).await,
            ShardFrame::Delete { .. } => Reply::Refused(Refusal::EraseForbidden),
            _ => return None,
        };
        self.sign_reply(&request, &digest, body)
    }

    async fn store_put(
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
        match self.store.get(from, key, *digest).await {
            Ok(Some(_)) => return Reply::Stored,
            Err(StorageError::DigestMismatch { .. }) => return Reply::Refused(Refusal::Conflict),
            _ => {}
        }
        if self.quota.admit(from, key, body.len()).is_err() {
            return Reply::Refused(Refusal::Quota);
        }
        match self.store.put(from, key, body).await {
            Ok(()) => Reply::Stored,
            Err(_) => Reply::Refused(Refusal::Unavailable),
        }
    }

    async fn serve_get(&self, owner: &NodeId, key: &ShardKey, digest: ShardDigest) -> Reply {
        match self.store.get(owner, key, digest).await {
            Ok(Some(bytes)) => Reply::Bytes {
                digest: ShardDigest::of(&bytes),
                body: bytes,
            },
            Ok(None) => Reply::Absent,
            Err(StorageError::DigestMismatch { .. }) => Reply::Corrupt,
            Err(_) => Reply::Refused(Refusal::Unavailable),
        }
    }

    /// 用自己的设备钥匙给回执签名；签不出来就不回（对端会按超时当成不可达）。
    fn sign_reply(
        &self,
        request: &ShardFrame,
        digest: &ShardDigest,
        reply: Reply,
    ) -> Option<Vec<u8>> {
        let proof = self
            .auth
            .prove(&frame::transcript(
                reply.kind(),
                request.key(),
                request.nonce(),
                digest,
            ))
            .ok()?;
        let key = *request.key();
        let nonce = *request.nonce();
        let frame = match reply {
            Reply::Stored => ShardFrame::Stored { key, nonce, proof },
            Reply::Bytes { digest, body } => ShardFrame::Bytes {
                key,
                nonce,
                digest,
                body,
                proof,
            },
            Reply::Absent => ShardFrame::Absent { key, nonce, proof },
            Reply::Corrupt => ShardFrame::Corrupt { key, nonce, proof },
            Reply::Refused(refusal) => ShardFrame::Refused {
                key,
                nonce,
                refusal,
                proof,
            },
        };
        frame.encode().ok()
    }
}
