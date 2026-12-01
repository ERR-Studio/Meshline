// SPDX-License-Identifier: GPL-3.0-or-later
//! 装配形态：节点持有传输，发现借用同一个句柄（一条 swarm、一个身份）。
//!
//! 这两个测试证明的是一件事：`Discovery::attach` 用的是**节点的那条通道**。如果它偷偷再起一条
//! swarm，下面第一条测试断言的身份与监听地址就会对不上，第二条测试里节点 A 的通道也看不到任何
//! 连接——它看到的连接会出现在发现私有的那条 swarm 上。

mod support;

use std::sync::Arc;
use std::time::Duration;

use meshline_discovery::bootstrap::BootstrapEntry;
use meshline_discovery::{Discovery, LookupPolicy};
use meshline_internet::{DhtConfig, DhtMode, InternetChannel, InternetConfig};
use support::Keys;

/// 起一条**归节点所有**的通道，并等它登记好监听地址。
async fn node_channel() -> Arc<InternetChannel> {
    let address = format!("/ip4/127.0.0.1/tcp/{}", support::free_port());
    let config = InternetConfig::listening(vec![address.parse().expect("loopback multiaddr")])
        .with_dht(DhtConfig {
            mode: DhtMode::Server,
            query_timeout: support::JOIN_BUDGET,
            ..DhtConfig::default()
        });
    let channel = Arc::new(
        InternetChannel::start(config)
            .await
            .expect("channel starts"),
    );
    let deadline = tokio::time::Instant::now() + support::JOIN_BUDGET;
    while channel.listen_addresses().is_empty() && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(
        !channel.listen_addresses().is_empty(),
        "the channel listens somewhere"
    );
    channel
}

fn policy() -> LookupPolicy {
    LookupPolicy::proxied(support::JOIN_BUDGET)
}

#[tokio::test]
async fn discovery_attaches_to_the_node_channel_and_reports_its_identity_and_listens() {
    tokio::time::timeout(support::TEST_TIMEOUT, async {
        let keys = Keys::new();
        let channel = node_channel().await;
        let discovery = Discovery::attach(
            Arc::clone(&channel),
            support::chain_with_no_live_entries(&keys),
            policy(),
        )
        .expect("the channel exposes a DHT handle");

        let local = channel
            .dht()
            .expect("a DHT handle on the node channel")
            .local_node();
        assert_eq!(discovery.local(), local, "发现报的就是节点那条通道的身份");

        let listens: Vec<String> = channel
            .listen_addresses()
            .into_iter()
            .map(|address| address.to_string())
            .collect();
        assert_eq!(
            discovery.listen_addresses(),
            listens,
            "监听地址来自同一条 swarm"
        );

        let peer = channel
            .peer_id_base58()
            .expect("a started channel has a peer id");
        let expected: Vec<String> = listens
            .iter()
            .map(|address| format!("{address}/p2p/{peer}"))
            .collect();
        assert_eq!(discovery.dialable_addresses(), expected);
    })
    .await
    .expect("the test finishes inside its budget");
}

#[tokio::test]
async fn a_peer_that_joins_through_attach_lands_on_the_nodes_own_swarm() {
    tokio::time::timeout(support::TEST_TIMEOUT, async {
        let keys = Keys::new();
        // 节点 A 只有传输，没有发现：这正是「节点持有通道」的形态。
        let node_a = node_channel().await;
        let a_dht = node_a.dht().expect("a DHT handle on the node channel");
        let a_peer = node_a
            .peer_id_base58()
            .expect("a started channel has a peer id");
        let a_addresses: Vec<String> = node_a
            .listen_addresses()
            .into_iter()
            .map(|address| format!("{address}/p2p/{a_peer}"))
            .collect();
        let entry = BootstrapEntry::new(
            *a_dht.local_node().as_bytes(),
            a_addresses,
            support::now_seconds(),
            keys.keys[0].public(),
        )
        .expect("valid entry");

        // 节点 B 的发现挂在 B 自己的通道上。
        let node_b = node_channel().await;
        let mut discovery = Discovery::attach(
            Arc::clone(&node_b),
            support::chain_with(&keys, vec![entry]),
            policy(),
        )
        .expect("the channel exposes a DHT handle");
        let report = discovery
            .join(support::now_seconds(), support::JOIN_BUDGET)
            .await
            .expect("join runs");

        assert!(report.joined(), "bootstrap brought B online");
        let deadline = tokio::time::Instant::now() + support::JOIN_BUDGET;
        while a_dht.connected_peers().is_empty() && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(
            !a_dht.connected_peers().is_empty(),
            "A 自己的通道看到了这次连接：B 拨的是 A 的节点通道，不是发现另起的 swarm"
        );
    })
    .await
    .expect("the test finishes inside its budget");
}
