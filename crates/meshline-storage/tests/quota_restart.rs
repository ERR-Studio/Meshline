// SPDX-License-Identifier: GPL-3.0-or-later
//! 配额活过重启：重启之后的账本从盘上的事实重建，所以那个已经超预算的对端仍然被拒。
//!
//! 这里跑的是真的收件端：请求从线上帧解出来、验签、核对字节，然后才落盘。唯一的替身是密码学
//! （`common::identity` 用逐字节混合代替 Ed25519）。

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::Scratch;
use common::identity::{Auth, Directory};
use meshline_core::{BlobId, DeviceId, NodeId};
use meshline_storage::{
    FileShardStore, PeerAuth, QuotaConfig, Refusal, ShardDigest, ShardFrame, ShardKey, ShardProof,
    ShardService, remote::frame,
};

/// 一条测试的硬预算。
const BUDGET: Duration = Duration::from_secs(20);

fn peer() -> NodeId {
    NodeId::from_bytes([0xa1; NodeId::LEN])
}

fn key(index: u16) -> ShardKey {
    ShardKey::new(BlobId::from_bytes([0x2c; BlobId::LEN]), 0, 0, index)
}

fn body(index: u16) -> Vec<u8> {
    (0..60)
        .map(|offset| (offset as u8) ^ (index as u8))
        .collect()
}

fn trusted() -> (Arc<Auth>, Arc<Directory>) {
    let directory = Arc::new(Directory::default());
    let device = DeviceId::from_bytes([0x1a; DeviceId::LEN]);
    directory.add(peer(), device, 0x11);
    (
        Auth::new(peer(), device, 0x11, Arc::clone(&directory)),
        directory,
    )
}

fn put(auth: &Auth, index: u16, bytes: &[u8]) -> Vec<u8> {
    let digest = ShardDigest::of(bytes);
    let nonce = [index as u8; frame::NONCE_LEN];
    let signed = frame::transcript(frame::KIND_PUT, &key(index), &nonce, &digest, &[]);
    let proof: ShardProof = auth.prove(&signed).expect("prove");
    ShardFrame::Put {
        key: key(index),
        nonce,
        digest,
        body: bytes.to_vec(),
        proof,
    }
    .encode()
    .expect("encode")
}

/// 一条回执里的拒绝理由。
fn refusal_of(reply: &[u8]) -> Refusal {
    match ShardFrame::decode(reply).expect("a decodable reply") {
        ShardFrame::Refused { refusal, .. } => refusal,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn service(root: &std::path::Path, auth: Arc<Auth>) -> (ShardService, Arc<FileShardStore>) {
    let store = Arc::new(FileShardStore::open(root).expect("open the shard directory"));
    let service = ShardService::new(
        Arc::clone(&store) as Arc<dyn meshline_storage::ShardStore>,
        auth,
        QuotaConfig {
            max_bytes_per_peer: 100,
            max_shards_per_peer: 8,
        },
        true,
    );
    (service, store)
}

#[tokio::test]
async fn a_peer_that_was_over_budget_before_a_restart_is_still_refused() {
    tokio::time::timeout(BUDGET, async {
        let scratch = Scratch::new("quota-restart");
        let (auth, _directory) = trusted();

        // 第一个进程：收下两片 60 字节，账上是 120 > 100 之前的那一片刚好被收下。
        let (first, _store) = service(scratch.path(), Arc::clone(&auth));
        let reply = first
            .handle(&peer(), &put(&auth, 0, &body(0)))
            .await
            .expect("the service answers");
        assert!(
            matches!(
                ShardFrame::decode(&reply).expect("decode"),
                ShardFrame::Stored { .. }
            ),
            "the first shard fits in the budget"
        );
        assert_eq!(first.used_bytes(&peer()), 60);
        drop(first);
        drop(_store);

        // 第二个进程：同一个目录、空的账本。下一次准入要从盘上读回 60 字节。
        let (second, _store) = service(scratch.path(), Arc::clone(&auth));
        assert_eq!(
            second.used_bytes(&peer()),
            60,
            "the bytes already on disk are visible before the first write of this process"
        );
        let reply = second
            .handle(&peer(), &put(&auth, 1, &body(1)))
            .await
            .expect("the service answers");
        assert_eq!(
            refusal_of(&reply),
            Refusal::Quota,
            "a restart does not hand the peer a fresh budget"
        );

        // 一片更小的还能进：账本记得的是真实占用，不是「一票否决」。
        let small = body(2)[..30].to_vec();
        let reply = second
            .handle(&peer(), &put(&auth, 2, &small))
            .await
            .expect("the service answers");
        // 收下了；`durable` 是这一端对自己仓库的声明，Windows 上它签不出断电保证。
        assert!(matches!(
            ShardFrame::decode(&reply).expect("decode"),
            ShardFrame::Stored { durable, .. } if durable == cfg!(unix)
        ));
        assert_eq!(second.used_bytes(&peer()), 90);
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn two_concurrent_shards_from_one_peer_cannot_both_pass_the_budget() {
    tokio::time::timeout(BUDGET, async {
        let scratch = Scratch::new("quota-race");
        let (auth, _directory) = trusted();
        let (service, _store) = service(scratch.path(), Arc::clone(&auth));

        // 两片各 60 字节、预算 100：并发的两份里只能有一份进得去。
        let (first_body, second_body) = (put(&auth, 0, &body(0)), put(&auth, 1, &body(1)));
        let who = peer();
        let (first, second) = tokio::join!(
            service.handle(&who, &first_body),
            service.handle(&who, &second_body),
        );
        let answers = [first, second]
            .into_iter()
            .map(|reply| ShardFrame::decode(&reply.expect("answered")).expect("decode"))
            .map(|frame| match frame {
                ShardFrame::Stored { .. } => "stored",
                ShardFrame::Refused { .. } => "refused",
                other => panic!("unexpected reply {other:?}"),
            })
            .collect::<Vec<_>>();
        assert!(
            answers.contains(&"stored") && answers.contains(&"refused"),
            "one 60-byte shard fits in 100 bytes, two do not: {answers:?}"
        );
        assert!(service.used_bytes(&who) <= 100);
    })
    .await
    .expect("bounded");
}
