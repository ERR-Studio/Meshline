// SPDX-License-Identifier: GPL-3.0-or-later
//! 双轨入网：bootstrap 先打、DHT 接手，谁都可以缺席（`C-DISC-1`、`C-DISC-2`、`C-DISC-3`）。
//!
//! 每个测试都起真的进程内 swarm：真的 TCP、真的 Noise 握手、真的 `/ipfs/kad/1.0.0`。被造出来的
//! 只有 bootstrap **列表**这一份数据。

mod support;

use meshline_discovery::{LookupPolicy, Record, RecordKey, key::DayBucket};
use support::{Keys, chain_with, chain_with_no_live_entries, entry_for, node};

#[tokio::test]
async fn every_record_type_survives_a_publish_and_a_resolve() {
    tokio::time::timeout(support::TEST_TIMEOUT, async {
        let keys = Keys::new();
        let mut publisher = node(chain_with_no_live_entries(&keys)).await;
        let entry = entry_for(&publisher, keys.keys[0].public(), support::now_seconds());
        let mut reader = node(chain_with(&keys, vec![entry])).await;
        reader
            .discovery
            .join(support::now_seconds(), support::JOIN_BUDGET)
            .await
            .expect("join runs");
        assert!(support::wait_joined(&reader.discovery).await);

        let now = support::now_seconds();
        let day = DayBucket::from_unix_seconds(now);
        let channel = [0x5au8; 32];
        for payload in support::sample_payloads(channel, day) {
            let record = Record::seal(payload, now, &keys.keys[0]).expect("the record seals");
            publisher
                .discovery
                .publish(&record, now)
                .await
                .expect("the publisher stores the record");
            let resolution = reader
                .discovery
                .resolve(record.key(), now)
                .await
                .expect("the lookup completes");
            let found = resolution.record.expect("the record resolves");
            assert_eq!(found, record, "{} round-trips", record.kind());
        }
    })
    .await
    .expect("the test finishes inside its budget");
}

#[tokio::test]
async fn a_day_rollover_moves_the_channel_and_inbox_keys() {
    tokio::time::timeout(support::TEST_TIMEOUT, async {
        let keys = Keys::new();
        let mut publisher = node(chain_with_no_live_entries(&keys)).await;
        let entry = entry_for(&publisher, keys.keys[0].public(), support::now_seconds());
        let mut reader = node(chain_with(&keys, vec![entry])).await;
        reader
            .discovery
            .join(support::now_seconds(), support::JOIN_BUDGET)
            .await
            .expect("join runs");
        assert!(support::wait_joined(&reader.discovery).await);

        let now = support::now_seconds();
        let today = DayBucket::from_unix_seconds(now);
        let tomorrow = DayBucket::from_index(today.index() + 1);
        let channel = [0x33u8; 32];

        for (label, key_of) in [
            (
                "channel",
                RecordKey::channel as fn(&[u8; 32], DayBucket) -> RecordKey,
            ),
            (
                "inbox",
                RecordKey::inbox as fn(&[u8; 32], DayBucket) -> RecordKey,
            ),
        ] {
            let payload = if label == "channel" {
                meshline_discovery::Payload::Channel(meshline_discovery::record::ChannelInfo {
                    channel_id: channel,
                    day: today.index(),
                    body: b"descriptor".to_vec(),
                })
            } else {
                meshline_discovery::Payload::Inbox(meshline_discovery::record::ChannelInfo {
                    channel_id: channel,
                    day: today.index(),
                    body: b"requests".to_vec(),
                })
            };
            let record = Record::seal(payload, now, &keys.keys[0]).expect("seals");
            assert_eq!(record.key(), key_of(&channel, today));
            publisher
                .discovery
                .publish(&record, now)
                .await
                .expect("stored");

            let hit = reader
                .discovery
                .resolve(key_of(&channel, today), now)
                .await
                .expect("the lookup completes");
            assert!(hit.is_found(), "{label} resolves today");

            assert_ne!(
                key_of(&channel, today),
                key_of(&channel, tomorrow),
                "{label}: the key changes with the day"
            );
            let miss = reader
                .discovery
                .resolve(key_of(&channel, tomorrow), now)
                .await
                .expect("the lookup completes");
            assert!(!miss.is_found(), "{label}: tomorrow's key holds nothing");
        }
    })
    .await
    .expect("the test finishes inside its budget");
}

#[tokio::test]
async fn a_channel_lookup_defaults_to_the_one_hop_proxy() {
    tokio::time::timeout(support::TEST_TIMEOUT, async {
        let keys = Keys::new();
        let mut publisher = node(chain_with_no_live_entries(&keys)).await;
        let now = support::now_seconds();
        let day = DayBucket::from_unix_seconds(now);

        // 先发布、后接入读者：读者本地记录池里没有这份记录，查询才必须走网络。
        let record = Record::seal(
            meshline_discovery::Payload::Channel(meshline_discovery::record::ChannelInfo {
                channel_id: [0x77; 32],
                day: day.index(),
                body: b"descriptor".to_vec(),
            }),
            now,
            &keys.keys[0],
        )
        .expect("seals");
        publisher
            .discovery
            .publish(&record, now)
            .await
            .expect("stored");

        let entry = entry_for(&publisher, keys.keys[0].public(), now);
        let mut reader = node(chain_with(&keys, vec![entry])).await;
        reader
            .discovery
            .join(now, support::JOIN_BUDGET)
            .await
            .expect("join runs");
        assert!(support::wait_joined(&reader.discovery).await);
        assert!(
            reader
                .discovery
                .local_hit(record.key(), now)
                .await
                .expect("the local store is readable")
                .is_none(),
            "the reader must not hold the record locally"
        );

        let resolution = reader
            .discovery
            .resolve(record.key(), now)
            .await
            .expect("the lookup completes");
        assert!(resolution.is_found());
        match resolution.route {
            meshline_discovery::LookupRoute::Proxy { peer } => {
                assert_eq!(
                    peer,
                    publisher.node_id(),
                    "the publisher acted as the proxy"
                );
            }
            other => panic!("ADR-0012 requires a proxy hop by default, got {other:?}"),
        }

        // 显式要求直接查询时，结果也如实标成直接查询。
        let direct = reader
            .discovery
            .resolve_with(
                record.key(),
                now,
                LookupPolicy::direct(support::JOIN_BUDGET),
            )
            .await
            .expect("the lookup completes");
        assert_eq!(direct.route, meshline_discovery::LookupRoute::Direct);
        assert!(
            direct.is_found(),
            "the direct fallback still finds the record"
        );
    })
    .await
    .expect("the test finishes inside its budget");
}
