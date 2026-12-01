// SPDX-License-Identifier: GPL-3.0-or-later
//! 中继回退：真正的 circuit relay v2 转发，以及「中继不验载荷」。
//!
//! 对 `C-NET-2`（中继可选但可用）与 §6「转发路径上只有密文」：中继节点自己从不解码帧，它看到的
//! 只是被转发的字节流。

mod support;

use std::time::Duration;

use meshline_internet::{InternetConfig, Path, RelayMode};
use meshline_transport::Channel;
use support::{BUDGET, learn, listening, node};

async fn relay_with_identity() -> (meshline_internet::InternetChannel, String) {
    let (relay, address) = support::relay_server().await;
    let peer = relay.peer_id_base58().expect("relay has an identity");
    (relay, format!("{address}/p2p/{peer}"))
}

#[tokio::test]
async fn a_payload_traverses_a_relayed_circuit_and_the_relay_only_sees_bytes() {
    let (relay, relay_address) = relay_with_identity().await;
    let reserving = meshline_internet::InternetChannel::start(
        InternetConfig::outgoing_only().with_relay(RelayMode::Client {
            reserves_on: vec![relay_address.parse().expect("relay address")],
        }),
    )
    .await
    .expect("reserving client starts");
    let destination = node(&reserving);
    let circuit = reserving
        .wait_relay_reservation(BUDGET)
        .await
        .expect("relay accepted the reservation");

    let sender = support::outgoing().await;
    learn(&sender, destination, circuit).await;

    let payload = support::opaque_payload();
    sender
        .send(&destination, &payload)
        .await
        .expect("relayed delivery");
    assert_eq!(support::recv(&reserving).await, payload);

    assert_eq!(sender.path_of(&destination), Some(Path::Relay));
    assert_eq!(sender.relay_uses(), 1, "the circuit was used exactly once");
    assert_eq!(
        sender.plan().attempts()[0],
        Path::Direct,
        "direct is still tried first"
    );

    let relay_saw = tokio::time::timeout(Duration::from_millis(300), relay.recv()).await;
    assert!(
        relay_saw.is_err(),
        "the relay must forward opaque bytes, never decode a frame addressed to itself"
    );
}

#[tokio::test]
async fn a_relay_that_is_not_enabled_refuses_reservations() {
    // 角色配置没有启用中继的节点只是一个普通监听节点（`C-ROLE-3`）。
    let (plain, address) = listening("plain node").await;
    let plain_peer = plain.peer_id_base58().expect("identity");
    let reservation_target = format!("{address}/p2p/{plain_peer}");
    let client = meshline_internet::InternetChannel::start(
        InternetConfig::outgoing_only().with_relay(RelayMode::Client {
            reserves_on: vec![reservation_target.parse().expect("address")],
        }),
    )
    .await
    .expect("client starts");

    let refused = client.wait_relay_reservation(Duration::from_secs(2)).await;
    assert!(
        refused.is_err(),
        "a node whose role config does not enable relaying must not accept reservations"
    );
}

#[tokio::test]
async fn a_relay_client_keeps_its_own_direct_plan_first() {
    let (relay, relay_address) = relay_with_identity().await;
    let client = meshline_internet::InternetChannel::start(
        InternetConfig::outgoing_only().with_relay(RelayMode::Client {
            reserves_on: vec![relay_address.parse().expect("relay address")],
        }),
    )
    .await
    .expect("client starts");

    assert_eq!(client.plan().attempts()[0], Path::Direct);
    assert!(client.plan().has_relay_fallback());
    assert!(
        client.capability().requires_internet(),
        "the internet channel is the one that does need the internet"
    );
    let _ = relay;
}
