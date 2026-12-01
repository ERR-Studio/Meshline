// SPDX-License-Identifier: GPL-3.0-or-later
//! DHT 接线：真实的 Kademlia 线协议跑在进程内的真实 swarm 上。
//!
//! 这一层只验证「字节进得去、出得来」以及一跳代理查询的路径：记录语义（签名、键归属、
//! TTL）在 `meshline-discovery` 的测试里验证。

mod support;

use std::time::Duration;

use libp2p::Multiaddr;
use meshline_internet::{DhtConfig, DhtHandle, DhtMode, InternetChannel, InternetConfig};
use support::{BUDGET, free_port, loopback};

/// 起一个承担 DHT 服务端的监听节点，返回通道、句柄与带 `/p2p/` 的完整地址。
async fn dht_node(name: &str) -> (InternetChannel, DhtHandle, Multiaddr) {
    let port = free_port();
    let address = loopback(port);
    let config = InternetConfig::listening(vec![address.clone()]).with_dht(DhtConfig {
        mode: DhtMode::Server,
        ..DhtConfig::default()
    });
    let channel = InternetChannel::start(config)
        .await
        .unwrap_or_else(|error| panic!("{name} starts: {error}"));
    let handle = channel
        .dht()
        .expect("a started channel exposes a DHT handle");
    let peer = channel
        .peer_id_base58()
        .expect("a started channel has a peer id");
    let full: Multiaddr = format!("{address}/p2p/{peer}")
        .parse()
        .expect("a valid /p2p/ address");
    (channel, handle, full)
}

/// 等到路由表里至少有 `want` 个对端。
async fn routed(handle: &DhtHandle, want: usize) -> bool {
    let deadline = tokio::time::Instant::now() + BUDGET;
    while tokio::time::Instant::now() < deadline {
        if handle
            .view(BUDGET)
            .await
            .map(|view| view.peers)
            .unwrap_or(0)
            >= want
        {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    false
}

fn key(seed: u8) -> [u8; 32] {
    [seed; 32]
}

#[tokio::test]
async fn a_record_put_on_one_node_is_readable_from_another() {
    let (_first, first, first_addr) = dht_node("first").await;
    let (_second, second, _second_addr) = dht_node("second").await;

    second.add_addresses(&[first_addr.to_string()]);
    second.bootstrap(BUDGET).await.expect("bootstrap runs");
    assert!(routed(&second, 1).await, "the second node learns the first");
    assert!(routed(&first, 1).await, "the first node learns the second");

    let value = b"signed record bytes, opaque to the DHT".to_vec();
    first
        .put(key(1), value.clone(), Duration::from_secs(600), BUDGET)
        .await
        .expect("the record is stored");

    let found = second
        .get(key(1), BUDGET)
        .await
        .expect("the query completes")
        .expect("the record resolves");
    assert_eq!(found.value, value);
    assert_eq!(found.key, key(1));
}

#[tokio::test]
async fn an_absent_key_resolves_to_nothing_rather_than_an_error() {
    let (_first, _publisher, first_addr) = dht_node("absent first").await;
    let (_second, second, _second_addr) = dht_node("absent second").await;
    second.add_addresses(&[first_addr.to_string()]);
    second.bootstrap(BUDGET).await.expect("bootstrap runs");
    assert!(routed(&second, 1).await);

    let found = second
        .get(key(9), BUDGET)
        .await
        .expect("the query completes");
    assert!(found.is_none(), "nothing was published under that key");
}

#[tokio::test]
async fn a_lookup_can_be_proxied_through_one_connected_peer() {
    let (_publisher, publisher, publisher_addr) = dht_node("publisher").await;
    let (_proxy, proxy, proxy_addr) = dht_node("proxy").await;
    let (_client, client, _client_addr) = dht_node("client").await;

    proxy.add_addresses(&[publisher_addr.to_string()]);
    proxy.bootstrap(BUDGET).await.expect("proxy bootstraps");
    assert!(routed(&proxy, 1).await, "the proxy knows the publisher");

    client.add_addresses(&[proxy_addr.to_string()]);
    client.bootstrap(BUDGET).await.expect("client bootstraps");
    assert!(routed(&client, 1).await, "the client knows only the proxy");

    assert!(routed(&publisher, 1).await, "the publisher knows the proxy");
    let value = b"proxied record".to_vec();
    publisher
        .put(key(7), value.clone(), Duration::from_secs(600), BUDGET)
        .await
        .expect("the record is stored");

    let proxy_node = proxy.local_node();
    let _ = proxy_node;
    let found = client
        .get_via(proxy.local_node(), key(7), 4096, BUDGET)
        .await
        .expect("the proxied lookup answers")
        .expect("the proxied lookup finds the record");
    assert_eq!(found.value, value);
}
