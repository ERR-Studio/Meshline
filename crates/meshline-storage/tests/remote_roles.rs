// SPDX-License-Identifier: GPL-3.0-or-later
//! 角色：不承接分片的节点也要回话，回的是明确的拒绝。

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::cluster;
use meshline_core::{BlobId, NodeId};
use meshline_storage::{
    QuotaConfig, Refusal, ShardDigest, ShardFrame, ShardKey, ShardProof, ShardService,
};

const BUDGET: Duration = Duration::from_secs(10);

fn key(index: u16) -> ShardKey {
    ShardKey::new(BlobId::from_bytes([0x33; BlobId::LEN]), 0, 0, index)
}

fn generous() -> QuotaConfig {
    QuotaConfig {
        max_bytes_per_peer: 8 << 20,
        max_shards_per_peer: 1024,
    }
}

#[tokio::test]
async fn a_node_that_does_not_serve_refuses_instead_of_going_silent() {
    tokio::time::timeout(BUDGET, async {
        let cluster = cluster::cluster(generous(), 64 << 10).await;
        let store = Arc::new(meshline_storage::InMemoryShardStore::new());
        let idle = Arc::new(ShardService::new(
            store.clone(),
            cluster.a_auth.clone(),
            generous(),
            false,
        ));
        let request = ShardFrame::Put {
            key: key(0),
            nonce: [4_u8; 16],
            digest: ShardDigest::of(b"not for you"),
            body: b"not for you".to_vec(),
            proof: ShardProof {
                device: cluster.a_auth.device(),
                signature: common::identity::sign(
                    0x11,
                    &meshline_storage::remote::frame::transcript(
                        meshline_storage::remote::frame::KIND_PUT,
                        &key(0),
                        &[4_u8; 16],
                        &ShardDigest::of(b"not for you"),
                        &[],
                    ),
                ),
            },
        };
        let reply = idle
            .handle(
                &NodeId::from_bytes([0xa1; NodeId::LEN]),
                &request.encode().expect("encode"),
            )
            .await
            .expect("a node without the storage role still answers");
        assert_eq!(
            ShardFrame::decode(&reply).expect("decode").refusal(),
            Some(Refusal::Unavailable),
            "silence would look like an unreachable peer"
        );
        assert_eq!(store.len().expect("len"), 0, "nothing was stored");
    })
    .await
    .expect("bounded");
}
