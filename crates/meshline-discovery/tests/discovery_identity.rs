// SPDX-License-Identifier: GPL-3.0-or-later
//! 一个节点一份种子：libp2p 身份与记录签发钥匙必须来自同一份种子。
//!
//! 否则 `peer` 记录的键与节点标识对不上，别人按节点标识查不到它的 peer 记录。

mod support;

use meshline_discovery::bootstrap::BootstrapEntry;
use meshline_discovery::{LookupPolicy, Payload, Record, RecordKey};
use support::{Keys, chain_with, chain_with_no_live_entries, node};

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

#[tokio::test]
async fn an_entry_whose_address_names_another_identity_is_not_dialled() {
    tokio::time::timeout(support::TEST_TIMEOUT, async {
        let keys = Keys::new();
        let impostor_target = node(chain_with_no_live_entries(&keys)).await;

        // 条目身份是 A，地址却指向另一台活着的节点 B：版本链只比条目身份，不比对地址里的身份，
        // 所以绑定必须发生在拨号这一步。
        let entry = BootstrapEntry::new(
            support::identity(3),
            impostor_target.addresses.clone(),
            support::now_seconds(),
            keys.keys[0].public(),
        )
        .expect("valid entry");
        let mut joiner = node(chain_with(&keys, vec![entry])).await;
        let report = joiner
            .discovery
            .join(support::now_seconds(), support::JOIN_BUDGET)
            .await
            .expect("join runs");

        assert_eq!(
            report.bootstrap_peers, 0,
            "an address whose identity is not the entry's was not dialled"
        );
        assert!(!report.joined());
        assert_eq!(
            impostor_target.discovery.connected(),
            0,
            "the node behind the mismatched address was never contacted"
        );
    })
    .await
    .expect("the test finishes inside its budget");
}
