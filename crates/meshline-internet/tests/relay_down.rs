// SPDX-License-Identifier: GPL-3.0-or-later
//! 中继不可达，以及中继后来才出现：直连计划必须完整且不被中继绑架。
//!
//! 对 `C-NET-1`（先直连、后回退）与 `C-NET-2`（中继不可用不能让网络不可用）：一个死掉的中继
//! 地址不能让直连失败；直连已经建立之后，后出现的中继也不能被偷偷变成必经路径。

mod support;

use meshline_internet::Path;
use meshline_transport::Channel;
use support::{BUDGET, learn, listening, node, outgoing, recv};

/// 一个格式合法但没人监听的中继 circuit 地址。
fn dead_circuit(
    relay_label: &str,
    target: &meshline_internet::InternetChannel,
) -> libp2p::Multiaddr {
    let port = support::free_port();
    let target_peer = target.peer_id_base58().expect("identity");
    format!("/ip4/127.0.0.1/tcp/{port}/p2p/{relay_label}/p2p-circuit/p2p/{target_peer}")
        .parse()
        .expect("well formed circuit address")
}

#[tokio::test]
async fn direct_still_works_when_a_configured_relay_is_dead() {
    let (listener, address) = listening("listener").await;
    let dialer = outgoing().await;
    let destination = node(&listener);
    learn(&dialer, destination, address).await;
    learn(
        &dialer,
        destination,
        dead_circuit(
            "12D3KooWDpJ7As7BWAwRMfu1VU2WCqNjvq387JEYKDBj4kx6nXTN",
            &listener,
        ),
    )
    .await;

    let receipt = tokio::time::timeout(BUDGET, dialer.send(&destination, b"ciphertext"))
        .await
        .expect("bounded")
        .expect("direct delivery despite the dead relay");
    assert_eq!(receipt.bytes, 10);
    assert_eq!(recv(&listener).await, b"ciphertext");

    assert_eq!(dialer.path_of(&destination), Some(Path::Direct));
    assert_eq!(dialer.relay_uses(), 0, "the dead relay was never used");
}

#[tokio::test]
async fn a_relay_appearing_after_a_direct_session_does_not_become_mandatory() {
    let (listener, address) = listening("listener").await;
    let dialer = outgoing().await;
    let destination = node(&listener);
    learn(&dialer, destination, address).await;

    dialer.send(&destination, b"first").await.expect("direct");
    assert_eq!(recv(&listener).await, b"first");
    let dials_before = dialer.dial_attempts();

    // 「中继后来出现」：同一个对端又多了一个中继地址。
    learn(
        &dialer,
        destination,
        dead_circuit(
            "12D3KooWDpJ7As7BWAwRMfu1VU2WCqNjvq387JEYKDBj4kx6nXTN",
            &listener,
        ),
    )
    .await;
    dialer
        .send(&destination, b"second")
        .await
        .expect("still direct");
    assert_eq!(recv(&listener).await, b"second");

    assert_eq!(dialer.path_of(&destination), Some(Path::Direct));
    assert_eq!(
        dialer.relay_uses(),
        0,
        "a later relay never becomes mandatory"
    );
    assert_eq!(
        dialer.dial_attempts(),
        dials_before,
        "an established direct connection is not re-dialled through a new relay"
    );
}

#[tokio::test]
async fn an_unreachable_peer_reports_unreachable_within_the_dial_budget() {
    let policy = meshline_internet::DialPolicy::default()
        .with_direct_timeout(std::time::Duration::from_millis(300));
    let dialer = support::outgoing_with(policy).await;
    let listener = outgoing().await;
    let destination = node(&listener);
    let port = support::free_port();
    learn(&dialer, destination, support::loopback(port)).await;

    let started = std::time::Instant::now();
    let error = tokio::time::timeout(BUDGET, dialer.send(&destination, b"ciphertext"))
        .await
        .expect("bounded by the dial budget")
        .err();
    assert!(
        error.is_some(),
        "a peer with no listener must not silently succeed"
    );
    assert!(
        started.elapsed() >= std::time::Duration::from_millis(300),
        "the configured direct timeout is honoured"
    );
    assert!(
        started.elapsed() < BUDGET,
        "the dial budget is the policy value, not an open-ended wait"
    );
}
