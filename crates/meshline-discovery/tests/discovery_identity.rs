//! 一个节点一份种子：libp2p 身份与记录签发钥匙必须来自同一份种子。
//!
//! 否则 `peer` 记录的键与节点标识对不上，别人按节点标识查不到它的 peer 记录。

mod support;

use meshline_discovery::{LookupPolicy, Payload, Record, RecordKey};
use support::{Keys, chain_with_no_live_entries};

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
