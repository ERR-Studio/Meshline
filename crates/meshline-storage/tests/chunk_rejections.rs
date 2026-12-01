// SPDX-License-Identifier: GPL-3.0-or-later
//! 段序列不合规就要被拒：重复的段、缺的段、与声明长度不符的总数，以及重复提交。
//!
//! 收件端只认一种成功：所有段都在、字节总数等于声明的整片长度、整片摘要对得上。其余一律拒绝并
//! 作废那一份，不留半份给下一条请求。

mod common;

use std::time::Duration;

use common::chunks::{ask, chunk, commit, refusal, service};
use meshline_storage::{ChunkMeta, MAX_SHARD_BYTES, Refusal, ShardDigest, ShardFrame};

/// 一条测试的硬预算。
const BUDGET: Duration = Duration::from_secs(120);

#[tokio::test]
async fn a_conflicting_duplicate_chunk_is_refused_and_the_partial_is_dropped() {
    tokio::time::timeout(BUDGET, async {
        let (service, store, auth) = service();
        let whole = common::payload(96);
        let digest = ShardDigest::of(&whole);
        let meta = ChunkMeta::new(0, 2, whole.len() as u32);

        let accepted = ask(&service, &chunk(&auth, meta, &whole[..48], 1, digest)).await;
        assert!(matches!(
            ShardFrame::decode(&accepted).expect("decode"),
            ShardFrame::Stored { durable: false, .. }
        ));

        // 同一个段号、不同的字节：协议违规，整份作废。
        let refused = ask(
            &service,
            &chunk(&auth, meta, b"different bytes entirely", 2, digest),
        )
        .await;
        assert_eq!(refusal(&refused), Refusal::Malformed);

        // 作废之后提交也拿不到东西。
        let refused = ask(&service, &commit(&auth, meta, digest, 0xf0)).await;
        assert_eq!(refusal(&refused), Refusal::Malformed);
        assert_eq!(store.len().expect("len"), 0, "nothing was stored");
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn a_commit_with_a_missing_chunk_is_refused() {
    tokio::time::timeout(BUDGET, async {
        let (service, store, auth) = service();
        let whole = common::payload(96);
        let digest = ShardDigest::of(&whole);
        let meta = ChunkMeta::new(0, 2, whole.len() as u32);

        ask(&service, &chunk(&auth, meta, &whole[..48], 1, digest)).await;
        let refused = ask(&service, &commit(&auth, meta, digest, 0xf0)).await;
        assert_eq!(
            refusal(&refused),
            Refusal::Malformed,
            "one chunk is missing"
        );
        assert_eq!(store.len().expect("len"), 0);
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn a_chunk_stream_that_disagrees_with_its_declared_size_is_refused() {
    tokio::time::timeout(BUDGET, async {
        let (service, store, auth) = service();
        let whole = common::payload(96);
        let digest = ShardDigest::of(&whole);

        // 声明 200 字节，实际只送来 96：提交时对不上。
        let meta = ChunkMeta::new(0, 2, 200);
        let a = ask(&service, &chunk(&auth, meta, &whole[..48], 1, digest)).await;
        let b = ask(
            &service,
            &chunk(&auth, ChunkMeta::new(1, 2, 200), &whole[48..], 2, digest),
        )
        .await;
        assert!(matches!(
            ShardFrame::decode(&a).expect("decode"),
            ShardFrame::Stored { .. }
        ));
        assert!(matches!(
            ShardFrame::decode(&b).expect("decode"),
            ShardFrame::Stored { .. }
        ));
        let refused = ask(&service, &commit(&auth, meta, digest, 0xf0)).await;
        assert_eq!(refusal(&refused), Refusal::Malformed);
        assert_eq!(store.len().expect("len"), 0);

        // 声明得比送来的还小：第二段自己就超了。
        let tiny = ChunkMeta::new(1, 2, 60);
        assert!(matches!(
            ShardFrame::decode(
                &ask(
                    &service,
                    &chunk(&auth, ChunkMeta::new(0, 2, 60), &whole[..48], 3, digest)
                )
                .await
            )
            .expect("decode"),
            ShardFrame::Stored { .. }
        ));
        let refused = ask(&service, &chunk(&auth, tiny, &whole[48..], 4, digest)).await;
        assert_eq!(refusal(&refused), Refusal::Malformed);
        assert_eq!(store.len().expect("len"), 0);
        assert!(MAX_SHARD_BYTES > whole.len());
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn a_repeated_commit_is_answered_as_stored_instead_of_malformed() {
    tokio::time::timeout(BUDGET, async {
        let (service, store, auth) = service();
        let whole = common::payload(96);
        let digest = ShardDigest::of(&whole);
        let meta = ChunkMeta::new(0, 2, whole.len() as u32);

        ask(&service, &chunk(&auth, meta, &whole[..48], 1, digest)).await;
        ask(
            &service,
            &chunk(&auth, ChunkMeta::new(1, 2, 96), &whole[48..], 2, digest),
        )
        .await;
        let first = ask(&service, &commit(&auth, meta, digest, 0xf0)).await;
        assert!(matches!(
            ShardFrame::decode(&first).expect("decode"),
            ShardFrame::Stored { .. }
        ));

        // 回执丢了、对端重发一次提交（新的随机数）：这一片已经在仓库里，答案仍是「收下了」。
        let again = ask(&service, &commit(&auth, meta, digest, 0xf1)).await;
        assert!(matches!(
            ShardFrame::decode(&again).expect("decode"),
            ShardFrame::Stored { .. }
        ));
        assert_eq!(store.len().expect("len"), 1, "stored once, answered twice");
    })
    .await
    .expect("bounded");
}
