// SPDX-License-Identifier: GPL-3.0-or-later
//! 慢链路不是失联：超时预算按载荷长度放宽。

mod common;

use std::time::Duration;

use std::sync::Arc;

use common::cluster::{self, Cluster};
use meshline_core::{BlobId, NodeId};
use meshline_storage::{QuotaConfig, ShardDigest, ShardKey, ShardStore};

const BUDGET: Duration = Duration::from_secs(20);

fn key(index: u16) -> ShardKey {
    ShardKey::new(BlobId::from_bytes([0x33; BlobId::LEN]), 0, 0, index)
}

fn peer_b(_cluster: &Cluster) -> NodeId {
    NodeId::from_bytes([0xb2; NodeId::LEN])
}

fn generous() -> QuotaConfig {
    QuotaConfig {
        max_bytes_per_peer: 8 << 20,
        max_shards_per_peer: 1024,
    }
}

#[tokio::test]
async fn a_slow_link_is_not_mistaken_for_an_unreachable_peer() {
    tokio::time::timeout(BUDGET, async {
        let cluster = cluster::cluster(generous(), 32 << 20).await;
        // 每次尝试的基础预算只有 100 ms；一片 512 KiB 按这个替身的速率要将近一秒才推得完。
        let per_byte = Duration::from_micros(2);
        let store = cluster::slow_client(cluster.a.clone(), cluster.a_auth.clone(), per_byte);
        let body = vec![0x5a_u8; 512 * 1024];
        let digest = ShardDigest::of(&body);

        cluster::with_timeout("slow put", store.put(&peer_b(&cluster), &key(7), &body))
            .await
            .expect("a slow link still counts as reachable");
        assert_eq!(store.counts().unreachable, 0);

        let back = cluster::with_timeout(
            "slow get",
            store.get(&peer_b(&cluster), &key(7), digest, body.len()),
        )
        .await
        .expect("readable over the same link")
        .expect("present");
        assert_eq!(back, body);
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn a_slow_reply_is_not_mistaken_for_an_unreachable_peer() {
    tokio::time::timeout(BUDGET, async {
        let cluster = cluster::cluster(generous(), 32 << 20).await;
        // 取回一片的回执带着整片字节：按字节计的延迟落在**回执方向**，不是请求方向。
        let body = vec![0x3c_u8; 512 * 1024];
        let digest = ShardDigest::of(&body);
        let fast = cluster::client(
            cluster.a.clone(),
            cluster.a_auth.clone(),
            cluster::quick_policy(),
        );
        cluster::with_timeout("put", fast.put(&peer_b(&cluster), &key(9), &body))
            .await
            .expect("stored over the fast path");

        let per_byte = Duration::from_micros(2);
        let slow_reply = cluster::slow_reply_capacity(&cluster, per_byte);
        let slow_serve = cluster::serve(slow_reply, Arc::clone(&cluster.service));
        cluster.serving.abort();

        let client = cluster::slow_client(cluster.a.clone(), cluster.a_auth.clone(), per_byte);
        let back = cluster::with_timeout(
            "slow get",
            client.get(&peer_b(&cluster), &key(9), digest, body.len()),
        )
        .await
        .expect("a slow reply still counts as reachable")
        .expect("present");
        assert_eq!(back, body);
        assert_eq!(client.counts().unreachable, 0);
        slow_serve.abort();
    })
    .await
    .expect("bounded");
}
