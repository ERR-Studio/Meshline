// SPDX-License-Identifier: GPL-3.0-or-later
//! 本地链路端到端：互联网通道**完全不装配**，两个节点仍要交换真实分帧报文。
//!
//! 对应规格「传输层」`C-LINK-1`/`C-LINK-3`：链路可插拔，互联网不可用不影响本地直连。这里用
//! 的是确定性测试传输 [`SimMedium`]，不是网络实现；真实 OS 绑定见 `crates/meshline-local-link/src/adapters.rs`。

use std::sync::Arc;
use std::time::Duration;

use meshline_core::NodeId;
use meshline_local_link::{LinkKind, LinkProfile, SimLink, SimMedium};
use meshline_transport::{Channel, ChannelKind, RoutePolicy, Router, frame};

const BUDGET: Duration = Duration::from_secs(2);

fn node(seed: u8) -> NodeId {
    NodeId::from_bytes([seed; NodeId::LEN])
}

async fn drain(link: &SimLink, count: usize) -> Vec<(Vec<u8>, u64)> {
    let mut frames = Vec::with_capacity(count);
    for _ in 0..count {
        let (inbound, arrived_at) = tokio::time::timeout(BUDGET, link.recv_stamped())
            .await
            .expect("frame inside the test budget")
            .expect("frame delivered");
        frames.push((inbound.payload, arrived_at));
    }
    frames
}

#[tokio::test]
async fn two_bluetooth_only_nodes_exchange_a_payload_end_to_end() {
    let medium = SimMedium::new(0x5eed);
    let sender_id = node(1);
    let receiver_id = node(2);
    let sender = Arc::new(medium.attach(sender_id, LinkProfile::bluetooth()));
    let receiver = medium.attach(receiver_id, LinkProfile::bluetooth());

    let router = Router::new(
        vec![Arc::clone(&sender) as Arc<dyn Channel>],
        RoutePolicy::new([ChannelKind::Bluetooth]),
    );
    assert!(
        router
            .capabilities()
            .iter()
            .all(|cap| !cap.requires_internet()),
        "no channel in this test needs the internet"
    );

    let payload: Vec<u8> = (0..1000u32).map(|byte| (byte % 251) as u8).collect();
    let frames = frame::fragment(&payload, sender.max_payload()).expect("non-empty mtu");
    assert_eq!(frames.len(), 5, "1000 bytes do not fit one BLE frame");

    let delivery = router
        .send_batch(&receiver_id, &frames)
        .await
        .expect("bluetooth delivery");
    assert_eq!(delivery.frames(), frames.len());
    assert!(!delivery.migrated());

    let received = drain(&receiver, frames.len()).await;
    let rejoined = frame::reassemble(
        &received
            .iter()
            .map(|(bytes, _)| bytes.clone())
            .collect::<Vec<_>>(),
    );
    assert_eq!(
        rejoined, payload,
        "the payload survives framing byte for byte"
    );
    assert!(
        received.windows(2).all(|pair| pair[0].1 < pair[1].1),
        "the virtual clock advances by the link's nominal latency"
    );
    assert_eq!(received[0].1, 25, "one hop on BLE costs rtt/2 = 25 ms");
}

#[tokio::test]
async fn lora_frames_are_capped_at_51_bytes_and_arrive_a_second_apart() {
    let medium = SimMedium::new(7);
    let sender = Arc::new(medium.attach(node(3), LinkProfile::lora()));
    let receiver = medium.attach(node(4), LinkProfile::lora());
    let router = Router::new(
        vec![Arc::clone(&sender) as Arc<dyn Channel>],
        RoutePolicy::new([ChannelKind::Lora]),
    );

    let payload = vec![0xa5u8; 200];
    let frames = frame::fragment(&payload, sender.max_payload()).expect("non-empty mtu");
    assert_eq!(frames.len(), 4);
    router
        .send_batch(&node(4), &frames)
        .await
        .expect("lora delivery");

    let received = drain(&receiver, frames.len()).await;
    assert!(received.iter().all(|(bytes, _)| bytes.len() <= 51));
    let arrivals: Vec<u64> = received.iter().map(|(_, at)| *at).collect();
    assert_eq!(arrivals, vec![1000, 2000, 3000, 4000]);
}

#[tokio::test]
async fn the_simulator_is_deterministic_and_its_loss_is_reproducible() {
    async fn run(seed: u64) -> (u64, u64, Vec<u64>) {
        let medium = SimMedium::new(seed);
        let sender = Arc::new(medium.attach(node(5), LinkProfile::lora()));
        let receiver = medium.attach(node(6), LinkProfile::lora());
        let mut arrivals = Vec::new();
        for index in 0..200u8 {
            sender
                .send(&node(6), &[index])
                .await
                .expect("frame accepted");
            if let Some((_, at)) = receiver.try_recv_stamped().await {
                arrivals.push(at);
            }
        }
        (medium.sent(), medium.dropped(), arrivals)
    }

    let first = run(0xdead_beef).await;
    let second = run(0xdead_beef).await;
    assert_eq!(first, second, "same seed, same outcomes");
    assert_eq!(first.0, 200, "every frame counts as sent");
    assert!(
        first.1 > 0,
        "the LoRa profile's 5% loss is actually applied"
    );
    assert!(first.1 < 200, "loss is a fraction, not a shutdown");
}

#[tokio::test]
async fn a_link_with_no_peer_in_range_reports_it_instead_of_inventing_delivery() {
    let medium = SimMedium::new(1);
    let loner = medium.attach(node(7), LinkProfile::wifi_direct());
    let error = loner.send(&node(8), b"ciphertext").await.err();
    assert!(matches!(
        error,
        Some(meshline_transport::ChannelError::PeerUnreachable { .. })
    ));
    assert!(
        LinkKind::ALL
            .iter()
            .all(|kind| !kind.channel_kind().requires_internet())
    );
}
