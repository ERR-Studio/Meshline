// SPDX-License-Identifier: GPL-3.0-or-later
//! 附件端到端：先封装，再经存储服务分片存放，收件人取回后解封，逐字节相同。
//!
//! 存储面是真的：`StorageService` 选档、分片、纠删编码、按门槛重建。
//!
//! **两个节点共享同一个存储面**，在一个进程里扮演「一个集群」。共享会掩盖一切真实的跨节点搬运
//! 缺陷——所以测试名字里必须写明 shared plane：跨节点清单取回还没有网络路径（线程报告里记了
//! 这条欠账），等到它存在，这个测试就要换成两个节点各自存储面、经网络取回清单的版本。

mod support;

use std::time::Duration;

use support::{Pair, any_contains, contains, eventually, session};

const ATTACHMENT: &[u8] = b"quarterly numbers: 42, 43, 44; do not forward";

#[tokio::test]
async fn an_attachment_round_trips_through_the_shared_storage_plane_and_b_reconstructs_it() {
    tokio::time::timeout(Duration::from_secs(90), async {
        let pair = Pair::start().await;
        session(&pair.a, &pair.b).await;

        let id = pair
            .a
            .send_direct(pair.b.identity(), b"see attached", Some(ATTACHMENT))
            .await
            .expect("send with an attachment");
        let received = eventually("b to hold the message", || async {
            pair.b.received_message(&id).await
        })
        .await;
        let blob = received
            .attachment()
            .expect("the message carries a reference");

        let rebuilt = pair
            .b
            .load_attachment(pair.a.identity(), &blob)
            .await
            .expect("b reconstructs the attachment");
        assert_eq!(rebuilt, ATTACHMENT, "byte-identical after the round trip");

        // 存储服务收到的只有密文：封过的字节，既不含明文也不是原文本身。
        let stored = pair.a.storage_observations();
        assert_eq!(stored.len(), 1, "one sealed object was handed to storage");
        assert!(
            !any_contains(&stored, ATTACHMENT),
            "plaintext reached the storage port"
        );
        assert_ne!(stored[0], ATTACHMENT.to_vec());

        // 链路上同样没有明文。
        for observation in pair
            .a
            .observations()
            .iter()
            .chain(pair.b.observations().iter())
        {
            assert!(!contains(&observation.bytes, ATTACHMENT));
        }

        // 对象确实被分片分布了，而不是只留在一个节点。
        let manifest = pair
            .a
            .storage()
            .service()
            .manifest(&blob)
            .expect("the manifest is readable")
            .expect("the object exists");
        let placed: usize = manifest
            .stripes
            .iter()
            .map(|stripe| stripe.slots.len())
            .sum();
        assert!(
            placed >= manifest.policy.total_shards() as usize,
            "every shard of the stripe was placed"
        );
        assert_eq!(
            usize::from(manifest.stripe_count),
            manifest.stripes.len(),
            "the manifest describes every stripe of the object"
        );
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn an_earlier_attachment_still_opens_after_handshake_churn() {
    tokio::time::timeout(Duration::from_secs(90), async {
        let pair = Pair::start().await;
        session(&pair.a, &pair.b).await;

        let id = pair
            .a
            .send_direct(pair.b.identity(), b"first", Some(ATTACHMENT))
            .await
            .expect("send with an attachment");
        let received = eventually("b to hold the message", || async {
            pair.b.received_message(&id).await
        })
        .await;
        let blob = received.attachment().expect("a reference");

        // B 主动再握 6 次手：每握一次手都会生成一份新密钥，只留最近几份的历史会把最早的那份挤掉
        // （节点保留 4 份）。附件的密钥在到达时就被钉住，所以这六次换代都动不到它。
        for _ in 0..6 {
            session(&pair.b, &pair.a).await;
        }

        let rebuilt = pair
            .b
            .load_attachment(pair.a.identity(), &blob)
            .await
            .expect("the attachment sealed with the earlier session still opens");
        assert_eq!(rebuilt, ATTACHMENT);
    })
    .await
    .expect("bounded");
}
