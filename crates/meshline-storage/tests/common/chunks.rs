// SPDX-License-Identifier: GPL-3.0-or-later
//! 直接对收件端投递分片帧的测试装配：签名替身、分段帧与提交帧的构造。
//!
//! 这里绕开客户端仓库，专门喂收件端各种不合规的段序列。

#![allow(dead_code)]

use std::sync::Arc;

use super::payload;

use meshline_core::{BlobId, DeviceId, NodeId};
use meshline_storage::{
    InMemoryShardStore, PeerAuth, QuotaConfig, Refusal, ShardDigest, ShardFrame, ShardKey,
    ShardProof, ShardService, ShardStore,
    remote::frame::{self, ChunkMeta, NONCE_LEN},
};

use super::identity::{Auth, Directory};

/// 一个慷慨的配额：这些测试只关心段序列，不关心预算。
fn generous() -> QuotaConfig {
    QuotaConfig {
        max_bytes_per_peer: 8 << 20,
        max_shards_per_peer: 1024,
    }
}

/// 一条收件端，用来直接丢入站帧。
pub fn service() -> (
    Arc<ShardService>,
    Arc<InMemoryShardStore>,
    Arc<dyn PeerAuth>,
) {
    let directory = Arc::new(Directory::default());
    let peer = NodeId::from_bytes([0xa1; NodeId::LEN]);
    let device = DeviceId::from_bytes([0x1a; DeviceId::LEN]);
    directory.add(peer, device, 0x11);
    let auth: Arc<dyn PeerAuth> = Auth::new(peer, device, 0x11, directory);
    let store = Arc::new(InMemoryShardStore::new());
    let service = Arc::new(ShardService::new(
        Arc::clone(&store) as Arc<dyn meshline_storage::ShardStore>,
        Arc::clone(&auth),
        generous(),
        true,
    ));
    (service, store, auth)
}

pub fn peer() -> NodeId {
    NodeId::from_bytes([0xa1; NodeId::LEN])
}

pub fn key() -> ShardKey {
    ShardKey::new(
        meshline_core::BlobId::from_bytes([0x3d; meshline_core::BlobId::LEN]),
        0,
        0,
        0,
    )
}

pub fn chunk(
    auth: &Arc<dyn PeerAuth>,
    meta: ChunkMeta,
    body: &[u8],
    nonce: u8,
    whole: ShardDigest,
) -> Vec<u8> {
    let digest = whole;
    let nonce = [nonce; frame::NONCE_LEN];
    let signed = frame::transcript(
        frame::KIND_PUT_CHUNK,
        &key(),
        &nonce,
        &digest,
        &meta.to_bytes(),
    );
    let proof: ShardProof = auth.prove(&signed).expect("prove");
    ShardFrame::PutChunk {
        key: key(),
        nonce,
        digest,
        meta,
        body: body.to_vec(),
        proof,
    }
    .encode()
    .expect("encode")
}

pub fn commit(
    auth: &Arc<dyn PeerAuth>,
    meta: ChunkMeta,
    digest: ShardDigest,
    nonce: u8,
) -> Vec<u8> {
    let nonce = [nonce; frame::NONCE_LEN];
    let signed = frame::transcript(
        frame::KIND_COMMIT,
        &key(),
        &nonce,
        &digest,
        &meta.to_bytes(),
    );
    let proof: ShardProof = auth.prove(&signed).expect("prove");
    ShardFrame::Commit {
        key: key(),
        nonce,
        digest,
        meta,
        proof,
    }
    .encode()
    .expect("encode")
}

pub fn refusal(reply: &[u8]) -> Refusal {
    match ShardFrame::decode(reply).expect("a decodable reply") {
        ShardFrame::Refused { refusal, .. } => refusal,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

pub async fn ask(service: &ShardService, request: &[u8]) -> Vec<u8> {
    service
        .handle(&peer(), request)
        .await
        .expect("the service answers a request")
}
