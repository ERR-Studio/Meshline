//! 双轨入网：bootstrap 先打、DHT 接手，谁都可以缺席（`C-DISC-1`、`C-DISC-2`、`C-DISC-3`）。
//!
//! 每个测试都起真的进程内 swarm：真的 TCP、真的 Noise 握手、真的 `/ipfs/kad/1.0.0`。被造出来的
//! 只有 bootstrap **列表**这一份数据。

mod support;

use std::time::Duration;

use meshline_discovery::bootstrap::BootstrapEntry;
use meshline_discovery::{LookupPolicy, Payload, Record, RecordKey};
use support::{Keys, chain_with, chain_with_no_live_entries, entry_for, node};

#[tokio::test]
async fn a_live_list_entry_is_enough_to_join() {
    tokio::time::timeout(support::TEST_TIMEOUT, async {
        let keys = Keys::new();
        let bootstrap = node(chain_with_no_live_entries(&keys)).await;

        let entry = entry_for(&bootstrap, keys.keys[0].public(), support::now_seconds());
        let mut joiner = node(chain_with(&keys, vec![entry])).await;

        let report = joiner
            .discovery
            .join(support::now_seconds(), support::JOIN_BUDGET)
            .await
            .expect("join runs");

        assert_eq!(report.bootstrap_entries, 1, "the list had one live entry");
        assert!(report.joined(), "bootstrap alone brought the node online");
        assert!(
            report.bootstrap_peers > 0,
            "the bootstrap stage, not the seed fallback, produced the peer"
        );
    })
    .await
    .expect("the test finishes inside its budget");
}

#[tokio::test]
async fn an_unreachable_list_does_not_stop_the_node_and_the_dht_stage_still_runs() {
    tokio::time::timeout(support::TEST_TIMEOUT, async {
        let keys = Keys::new();
        // 列表里唯一一条条目指向一个没人监听的端口。
        let dead = BootstrapEntry::new(
            [1u8; 32],
            vec![support::dead_address()],
            support::now_seconds(),
            keys.keys[0].public(),
        )
        .expect("valid entry");
        let known_peer = node(chain_with(&keys, vec![dead.clone()])).await;
        let mut joiner = node(chain_with(&keys, vec![dead])).await;

        // 「已经认识的对端」：上一次会话留下的地址。
        joiner.discovery.remember(
            known_peer.node_id(),
            known_peer.addresses.clone(),
            support::now_seconds(),
        );
        let report = joiner
            .discovery
            .join(support::now_seconds(), support::JOIN_BUDGET)
            .await
            .expect("join runs");
        assert_eq!(report.bootstrap_peers, 0, "the list itself gave nothing");
        assert!(
            support::wait_joined(&joiner.discovery).await,
            "the DHT stage joined through the peer the node already knew"
        );
    })
    .await
    .expect("the test finishes inside its budget");
}

#[tokio::test]
async fn one_dead_entry_beside_a_live_one_changes_nothing() {
    tokio::time::timeout(support::TEST_TIMEOUT, async {
        let keys = Keys::new();
        let bootstrap = node(chain_with_no_live_entries(&keys)).await;
        let entries = vec![
            BootstrapEntry::new(
                [2u8; 32],
                vec![support::dead_address()],
                support::now_seconds(),
                keys.keys[0].public(),
            )
            .expect("valid entry"),
            entry_for(&bootstrap, keys.keys[1].public(), support::now_seconds()),
        ];
        let mut joiner = node(chain_with(&keys, entries)).await;
        let report = joiner
            .discovery
            .join(support::now_seconds(), support::JOIN_BUDGET)
            .await
            .expect("join runs");
        assert_eq!(report.bootstrap_entries, 2);
        assert!(report.joined(), "one dead entry does not block the boot");
    })
    .await
    .expect("the test finishes inside its budget");
}

#[tokio::test]
async fn every_list_entry_dead_still_joins_from_a_known_peer() {
    tokio::time::timeout(support::TEST_TIMEOUT, async {
        let keys = Keys::new();
        let live_peer = node(chain_with_no_live_entries(&keys)).await;
        let dead: Vec<_> = (0..3)
            .map(|index| {
                BootstrapEntry::new(
                    [(10 + index) as u8; 32],
                    vec![support::dead_address()],
                    support::now_seconds(),
                    keys.keys[0].public(),
                )
                .expect("valid entry")
            })
            .collect();
        let mut joiner = node(chain_with(&keys, dead)).await;
        joiner.discovery.remember(
            live_peer.node_id(),
            live_peer.addresses.clone(),
            support::now_seconds(),
        );

        let report = joiner
            .discovery
            .join(support::now_seconds(), support::JOIN_BUDGET)
            .await
            .expect("join runs");
        assert_eq!(report.bootstrap_peers, 0, "no list entry answered");
        assert!(report.used_seed_fallback());
        assert!(support::wait_joined(&joiner.discovery).await);
        let routing = joiner
            .discovery
            .dht()
            .view(Duration::from_secs(5))
            .await
            .expect("the routing table is readable");
        assert!(routing.peers > 0, "the node is in the network after all");
    })
    .await
    .expect("the test finishes inside its budget");
}

#[tokio::test]
async fn a_list_with_nothing_live_leaves_the_node_running_and_alone() {
    tokio::time::timeout(support::TEST_TIMEOUT, async {
        let keys = Keys::new();
        let mut joiner = node(chain_with_no_live_entries(&keys)).await;
        let report = joiner
            .discovery
            .join(support::now_seconds(), support::JOIN_BUDGET)
            .await
            .expect("join still runs");
        assert_eq!(report.bootstrap_entries, 0, "the only entry aged out");
        assert!(!report.joined(), "there was nothing to join");
        // 无对端不是错误：节点照常存活，等着有人来找它。
        assert!(!joiner.addresses.is_empty(), "the node still listens");
    })
    .await
    .expect("the test finishes inside its budget");
}

#[tokio::test]
async fn one_seed_gives_one_node_identity_for_the_swarm_and_for_its_peer_record() {
    tokio::time::timeout(support::TEST_TIMEOUT, async {
        let keys = Keys::new();
        let seed = [0x42u8; 32];
        let port = support::free_port();
        let listen = format!("/ip4/127.0.0.1/tcp/{port}")
            .parse()
            .expect("valid loopback multiaddr");
        let config = meshline_internet::InternetConfig::listening(vec![listen]).with_dht(
            meshline_internet::DhtConfig {
                mode: meshline_internet::DhtMode::Server,
                ..meshline_internet::DhtConfig::default()
            },
        );
        let mut discovery = meshline_discovery::Discovery::start_from_seed(
            &seed,
            config,
            chain_with_no_live_entries(&keys),
            LookupPolicy::proxied(support::JOIN_BUDGET),
        )
        .await
        .expect("the node starts from a seed");

        // 同一份种子既是 libp2p 身份，也是记录签发钥匙：记录的键正好落在本端节点标识上。
        let record_key = meshline_discovery::Key::from_seed(&seed);
        let record = Record::seal(
            Payload::Peer(meshline_discovery::record::PeerInfo {
                addresses: discovery.dialable_addresses(),
                observed: Vec::new(),
                next_punch_at: 0,
            }),
            support::now_seconds(),
            &record_key,
        )
        .expect("seals");
        assert_eq!(
            record.key(),
            RecordKey::peer(discovery.local().as_bytes()),
            "a peer record lives under the node's own identity"
        );
        discovery
            .publish(&record, support::now_seconds())
            .await
            .expect("the node publishes its own peer record");
    })
    .await
    .expect("the test finishes inside its budget");
}
