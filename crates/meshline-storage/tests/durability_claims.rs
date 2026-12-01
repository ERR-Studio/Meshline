// SPDX-License-Identifier: GPL-3.0-or-later
//! `durable` 只认真话：对端的仓库活不过重启，回执就说「不持久」；落在盘上，才说「持久」。
//!
//! 这条测试盯的是「不许假装持久」：同一个搬运路径、同样的成功回执，唯一的差别是那一头的仓库
//! 是不是盘。

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::Scratch;
use common::identity::{Auth, Directory};
use common::wire::Wire;
use meshline_core::{BlobId, DeviceId, NodeId};
use meshline_storage::{
    FileShardStore, InMemoryShardStore, PeerAuth, QuotaConfig, RemoteShardStore, RequestPolicy,
    ShardDigest, ShardKey, ShardService, ShardStore,
};
use meshline_transport::Channel;

/// 一条测试的硬预算。
const BUDGET: Duration = Duration::from_secs(20);

fn key(index: u16) -> ShardKey {
    ShardKey::new(BlobId::from_bytes([0x63; BlobId::LEN]), 0, 0, index)
}

fn quota() -> QuotaConfig {
    QuotaConfig {
        max_bytes_per_peer: 8 << 20,
        max_shards_per_peer: 64,
    }
}

/// 一对「一个写入方 + 一个收件端」，收件端的仓库由调用方给。
fn pair(store: Arc<dyn ShardStore>) -> (Arc<RemoteShardStore>, NodeId, Arc<Wire>) {
    let wire = Wire::new(64 << 10);
    let directory = Arc::new(Directory::default());
    let a = NodeId::from_bytes([0xa1; NodeId::LEN]);
    let b = NodeId::from_bytes([0xb2; NodeId::LEN]);
    let a_device = DeviceId::from_bytes([0x1a; DeviceId::LEN]);
    let b_device = DeviceId::from_bytes([0x2b; DeviceId::LEN]);
    directory.add(a, a_device, 0x11);
    directory.add(b, b_device, 0x22);
    let a_auth: Arc<dyn PeerAuth> = Auth::new(a, a_device, 0x11, Arc::clone(&directory));
    let b_auth: Arc<dyn PeerAuth> = Auth::new(b, b_device, 0x22, directory);

    let endpoint_b = wire.attach(b);
    let service = Arc::new(ShardService::new(store, b_auth, quota(), true));
    common::cluster::serve(endpoint_b, service);

    let endpoint_a = wire.attach(a);
    let client = RemoteShardStore::new(
        a,
        endpoint_a.clone(),
        a_auth,
        RequestPolicy {
            timeout: Duration::from_millis(500),
            attempts: 3,
        },
    );
    let pump = Arc::clone(&client);
    tokio::spawn(async move {
        while let Ok(inbound) = endpoint_a.recv().await {
            pump.accept_reply(&inbound.from, &inbound.payload);
        }
    });
    (client, b, wire)
}

#[tokio::test]
async fn a_peer_whose_store_is_in_memory_never_claims_durability() {
    tokio::time::timeout(BUDGET, async {
        let (client, b, _wire) = pair(Arc::new(InMemoryShardStore::new()));
        let body = common::payload(2048);
        client
            .put(&b, &key(0), &body)
            .await
            .expect("the peer stores the shard");
        assert!(
            !client.holds_durably(&b, &key(0)),
            "a table in memory is not a store that survives a restart"
        );
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn a_peer_on_disk_signs_its_own_answer_after_the_commit() {
    tokio::time::timeout(BUDGET, async {
        let scratch = Scratch::new("claims");
        let disk = Arc::new(FileShardStore::open(scratch.path()).expect("open"));
        let (client, b, _wire) = pair(Arc::clone(&disk) as Arc<dyn ShardStore>);
        // 比单帧上限大：持久性只能来自「提交」之后的那一条回执。
        let body = common::payload(200 * 1024);
        client
            .put(&b, &key(1), &body)
            .await
            .expect("the peer stores the shard");
        // 回执说的是这一端仓库自己的答案：Unix 签得出「掉电之后还在」，Windows 签不出，所以答假。
        assert_eq!(
            client.holds_durably(&b, &key(1)),
            cfg!(unix),
            "the peer signed what its own store can promise"
        );
        // 签名说的就是事实：用同一个目录再打开一次，字节还在。
        let reopened = FileShardStore::open(scratch.path()).expect("reopen");
        let back = reopened
            .get(
                &NodeId::from_bytes([0xa1; NodeId::LEN]),
                &key(1),
                ShardDigest::of(&body),
                body.len(),
            )
            .await
            .expect("read back")
            .expect("present");
        assert_eq!(back, body);
    })
    .await
    .expect("bounded");
}
