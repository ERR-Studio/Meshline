// SPDX-License-Identifier: GPL-3.0-or-later
//! 直连：没有任何中继时，两个节点仍然要能谈。
//!
//! 这是 `C-NET-2` 的行为证据——「中继是可选组件，不可达不能让整个网络不可用」——同时证明通道
//! 只搬运字节、不看内容（规格 §6）。

mod support;

use meshline_internet::{InternetChannel, Path, RelayAvailability};
use meshline_transport::{Channel, ChannelError};
use support::{BUDGET, learn, listening, node, opaque_payload, outgoing, recv};

#[tokio::test]
async fn two_nodes_exchange_frames_directly_without_any_relay() {
    let (listener, address) = support::listening("listener").await;
    let dialer = support::outgoing().await;
    learn(&dialer, node(&listener), address).await;

    let payload = opaque_payload();
    let receipt = dialer
        .send(&node(&listener), &payload)
        .await
        .expect("direct delivery");
    assert_eq!(receipt.bytes, payload.len());
    assert_eq!(recv(&listener).await, payload);

    assert_eq!(dialer.path_of(&node(&listener)), Some(Path::Direct));
    assert_eq!(dialer.relay_uses(), 0, "no relay was involved");
    assert_eq!(listener.relay_uses(), 0);
}

#[tokio::test]
async fn the_channel_never_inspects_payload_semantics() {
    let (listener, address) = listening("opaque listener").await;
    let dialer = outgoing().await;
    learn(&dialer, node(&listener), address).await;

    let invalid_utf8 = vec![0xff_u8; 32];
    let frame_header_lookalike = vec![0x00, 0x00, 0x00, 0x01, 0x00];
    for payload in [invalid_utf8, frame_header_lookalike, Vec::new()] {
        dialer
            .send(&node(&listener), &payload)
            .await
            .expect("opaque payload");
        assert_eq!(recv(&listener).await, payload, "bytes survive verbatim");
    }
}

#[tokio::test]
async fn a_payload_over_the_frame_limit_is_refused_before_it_leaves() {
    let (listener, address) = listening("limit listener").await;
    let dialer = outgoing().await;
    learn(&dialer, node(&listener), address).await;

    let limit = dialer.capability().mtu;
    let error = dialer
        .send(&node(&listener), &vec![0u8; limit + 1])
        .await
        .err();
    match error {
        Some(ChannelError::TooLarge {
            limit: reported, ..
        }) => assert_eq!(reported, limit),
        other => panic!("expected TooLarge, got {other:?}"),
    }
}

#[tokio::test]
async fn an_unstarted_channel_says_so_instead_of_faking_a_connection() {
    let unstarted = InternetChannel::new(RelayAvailability::Unavailable, 1024);
    let peer = meshline_core::NodeId::from_bytes([7; meshline_core::NodeId::LEN]);
    match unstarted.send(&peer, b"ciphertext").await {
        Err(ChannelError::TooLarge { .. }) => panic!("1024 bytes fit"),
        Err(ChannelError::Unavailable { pending, .. }) => {
            assert!(pending.contains("start"), "{pending}");
        }
        other => panic!("expected Unavailable, got {other:?}"),
    }
    assert!(!unstarted.plan().has_relay_fallback());
}

#[tokio::test]
async fn an_unknown_peer_is_not_dialled_by_guesswork() {
    let dialer = support::outgoing().await;
    let stranger = meshline_core::NodeId::from_bytes([9; meshline_core::NodeId::LEN]);
    let error = tokio::time::timeout(BUDGET, dialer.send(&stranger, b"ciphertext"))
        .await
        .expect("bounded")
        .err();
    assert!(matches!(
        error,
        Some(ChannelError::NoAddress { .. } | ChannelError::PeerUnreachable { .. })
    ));
}
