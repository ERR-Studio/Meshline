// SPDX-License-Identifier: GPL-3.0-or-later
//! 远端搬运的失败语义：配额、不可达（与重试计数）、身份不过关、删除请求与答非所问的回执。
//!
//! 每条测试都有显式的超时预算——协议里任何一处等一下去都必须在预算内收场，否则测试失败而
//! 不是挂住。

mod common;

use std::time::Duration;

use common::cluster::{self, Cluster};
use meshline_core::{BlobId, NodeId};
use meshline_storage::{
    QuotaConfig, Refusal, ShardDigest, ShardFrame, ShardKey, ShardProof, ShardStore, StorageError,
};

/// 一条测试的硬预算。
const BUDGET: Duration = Duration::from_secs(10);

fn key(index: u16) -> ShardKey {
    ShardKey::new(BlobId::from_bytes([0x33; BlobId::LEN]), 0, 0, index)
}

fn peer_b(_cluster: &Cluster) -> NodeId {
    NodeId::from_bytes([0xb2; NodeId::LEN])
}

async fn with_timeout<F: std::future::Future>(what: &str, future: F) -> F::Output {
    match tokio::time::timeout(BUDGET, future).await {
        Ok(value) => value,
        Err(_) => panic!("{what} did not finish within {BUDGET:?}"),
    }
}

fn generous() -> QuotaConfig {
    QuotaConfig {
        max_bytes_per_peer: 8 << 20,
        max_shards_per_peer: 1024,
    }
}

#[tokio::test]
async fn a_peer_at_its_quota_refuses_and_nothing_is_stored() {
    let quota = QuotaConfig {
        max_bytes_per_peer: 8,
        max_shards_per_peer: 1024,
    };
    let cluster = cluster::cluster(quota, 64 << 10).await;
    let store = cluster::client(
        cluster.a.clone(),
        cluster.a_auth.clone(),
        cluster::quick_policy(),
    );
    let error = with_timeout("put", store.put(&peer_b(&cluster), &key(0), &[7_u8; 32]))
        .await
        .expect_err("the peer refuses beyond its quota");
    assert!(
        matches!(error, StorageError::Refused { reason, .. } if reason.contains("quota")),
        "got {error:?}"
    );
    assert_eq!(store.counts().refused, 1);
    assert_eq!(
        store.counts().retries,
        0,
        "a refusal is an answer, not a timeout"
    );
    let a_node = NodeId::from_bytes([0xa1; NodeId::LEN]);
    assert_eq!(cluster.service.used_bytes(&a_node), 0);
}

#[tokio::test]
async fn an_unreachable_peer_is_retried_then_reported_unreachable() {
    let cluster = cluster::cluster(generous(), 64 << 10).await;
    let store = cluster::client(
        cluster.a.clone(),
        cluster.a_auth.clone(),
        cluster::quick_policy(),
    );
    cluster.wire.take_down(&peer_b(&cluster));

    let error = with_timeout("put", store.put(&peer_b(&cluster), &key(0), b"unlucky"))
        .await
        .expect_err("an unreachable peer cannot accept a shard");
    assert!(
        matches!(error, StorageError::Unreachable { attempts, .. } if attempts == 3),
        "got {error:?}"
    );
    let counts = store.counts();
    assert_eq!(counts.unreachable, 1);
    assert_eq!(counts.retries, 2, "three attempts means two retries");
}

#[tokio::test]
async fn a_peer_that_is_not_a_contact_is_refused() {
    let cluster = cluster::cluster(generous(), 64 << 10).await;
    cluster.a_auth.directory().revoke(&peer_b(&cluster));
    let store = cluster::client(
        cluster.a.clone(),
        cluster.a_auth.clone(),
        cluster::quick_policy(),
    );
    let error = with_timeout("put", store.put(&peer_b(&cluster), &key(0), b"stranger"))
        .await
        .expect_err("a revoked peer is not trusted");
    assert!(
        matches!(error, StorageError::Untrusted { .. }),
        "got {error:?}"
    );
}

#[tokio::test]
async fn a_delete_request_is_refused_rather_than_honoured() {
    let cluster = cluster::cluster(generous(), 64 << 10).await;
    let store = cluster::client(
        cluster.a.clone(),
        cluster.a_auth.clone(),
        cluster::quick_policy(),
    );
    let body = b"still here".to_vec();
    let digest = ShardDigest::of(&body);
    with_timeout("put", store.put(&peer_b(&cluster), &key(0), &body))
        .await
        .expect("stored");

    // 直接走协议发一条删除：对端必须明确拒绝，而不是沉默（C-MSG-4）。
    let nonce = [9_u8; 16];
    let delete = ShardFrame::Delete {
        key: key(0),
        nonce,
        proof: ShardProof {
            device: cluster.a_auth.device(),
            signature: [0_u8; 64],
        },
    };
    let signed = meshline_storage::remote::frame::transcript(
        delete.kind(),
        delete.key(),
        delete.nonce(),
        &ShardDigest::from_bytes([0_u8; 16]),
        &delete.signed_tail(),
    );
    let proper = ShardProof {
        device: cluster.a_auth.device(),
        signature: common::identity::sign(0x11, &signed),
    };
    let reply = cluster
        .service
        .handle(
            &NodeId::from_bytes([0xa1; NodeId::LEN]),
            &ShardFrame::Delete {
                key: key(0),
                nonce,
                proof: proper,
            }
            .encode()
            .expect("encode"),
        )
        .await
        .expect("a delete gets an answer");
    let decoded = ShardFrame::decode(&reply).expect("decode");
    assert_eq!(decoded.refusal(), Some(Refusal::EraseForbidden));

    // 分片还在。
    let back = with_timeout("get", store.get(&peer_b(&cluster), &key(0), digest, 0))
        .await
        .expect("readable")
        .expect("the shard was not erased");
    assert_eq!(back, body);
}

#[tokio::test]
async fn a_reply_naming_another_key_is_rejected_without_a_retry() {
    let cluster = cluster::cluster(generous(), 64 << 10).await;
    let store = cluster::client(
        cluster.a.clone(),
        cluster.a_auth.clone(),
        cluster::quick_policy(),
    );
    let peer = peer_b(&cluster);

    // 一个「答非所问」的对端：把回执的键换成别的。先把诚实的那个收件端停掉。
    cluster.serving.abort();
    let rogue = cluster::serve_rogue(cluster.b.clone(), cluster.a_auth.clone());
    let error = with_timeout("put", store.put(&peer, &key(0), b"payload"))
        .await
        .expect_err("a reply for another key is not an answer to this request");
    assert!(matches!(error, StorageError::Frame { .. }), "got {error:?}");
    let counts = store.counts();
    assert_eq!(counts.retries, 0, "a protocol violation is not retried");
    rogue.abort();
}
