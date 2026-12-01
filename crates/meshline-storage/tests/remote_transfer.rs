//! 远端搬运的正常路径与损坏路径：一片分片真的到了对端、真的回来了，或者被明确拒绝。
//!
//! 每条测试都有显式的超时预算——协议里任何一处等一下去都必须在预算内收场，否则测试失败而
//! 不是挂住。

mod common;

use std::time::Duration;

use common::cluster::{self, Cluster};
use meshline_core::{BlobId, NodeId};
use meshline_storage::{QuotaConfig, ShardDigest, ShardKey, ShardStore, StorageError};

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
async fn a_shard_travels_to_a_trusted_peer_and_comes_back_intact() {
    let cluster = cluster::cluster(generous(), 64 << 10).await;
    let store = cluster::client(
        cluster.a.clone(),
        cluster.a_auth.clone(),
        cluster::quick_policy(),
    );
    let body = b"ciphertext shard bytes".to_vec();
    let digest = ShardDigest::of(&body);

    with_timeout("put", store.put(&peer_b(&cluster), &key(3), &body))
        .await
        .expect("the peer stores the shard");
    let a_node = NodeId::from_bytes([0xa1; NodeId::LEN]);
    assert_eq!(cluster.service.used_bytes(&a_node), body.len() as u64);

    let back = with_timeout("get", store.get(&peer_b(&cluster), &key(3), digest))
        .await
        .expect("the peer returns the shard")
        .expect("the shard is present");
    assert_eq!(back, body);

    let counts = store.counts();
    assert_eq!(counts.puts, 1);
    assert_eq!(counts.gets, 1);
    assert_eq!(counts.retries, 0);
    assert_eq!(counts.corrupt, 0);
}

#[tokio::test]
async fn a_shard_the_peer_does_not_hold_is_reported_as_absent() {
    let cluster = cluster::cluster(generous(), 64 << 10).await;
    let store = cluster::client(
        cluster.a.clone(),
        cluster.a_auth.clone(),
        cluster::quick_policy(),
    );
    let absent = with_timeout(
        "get",
        store.get(&peer_b(&cluster), &key(1), ShardDigest::of(b"nothing")),
    )
    .await
    .expect("an absent shard is not an error");
    assert!(absent.is_none());
}

#[tokio::test]
async fn a_corrupted_body_is_a_digest_mismatch_and_is_never_retried() {
    let cluster = cluster::cluster(generous(), 64 << 10).await;
    let store = cluster::client(
        cluster.a.clone(),
        cluster.a_auth.clone(),
        cluster::quick_policy(),
    );
    let body = b"the peer will mangle this".to_vec();
    with_timeout("put", store.put(&peer_b(&cluster), &key(0), &body))
        .await
        .expect("stored");

    // 请求里的摘要与收件端那份不符：它必须发现，而不是把字节交出来。
    let b = NodeId::from_bytes([0xb2; NodeId::LEN]);
    let error = with_timeout(
        "get",
        store.get(&b, &key(0), ShardDigest::of(b"other bytes")),
    )
    .await
    .expect_err("a mismatched digest is corruption");
    assert!(
        matches!(error, StorageError::DigestMismatch { index: 0 }),
        "got {error:?}"
    );
    let counts = store.counts();
    assert_eq!(counts.corrupt, 1);
    assert_eq!(counts.retries, 0, "a digest mismatch is never retried");
}
