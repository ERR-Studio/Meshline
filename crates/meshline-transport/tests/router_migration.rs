// SPDX-License-Identifier: GPL-3.0-or-later
//! 多通道路由的行为测试：选路、同时保活多条、链路死亡时迁移在途帧。
//!
//! 对应规格「传输层」`C-LINK-1`/`C-LINK-2`/`C-LINK-3`：上层只认 `Channel`，链路可替换，
//! 且不要求互联网通道存在。

mod support;

use std::sync::Arc;

use meshline_core::NodeId;
use meshline_transport::{ChannelKind, RoutePolicy, Router};
use support::TestLink;

fn peer() -> NodeId {
    NodeId::from_bytes([0x42; NodeId::LEN])
}

fn frames(count: usize) -> Vec<Vec<u8>> {
    (0..count)
        .map(|index| vec![u8::try_from(index).expect("small index"); 4])
        .collect()
}

#[tokio::test]
async fn sends_over_the_first_channel_in_the_policy_order() {
    let (bluetooth, bluetooth_log) = TestLink::new(ChannelKind::Bluetooth, 64, usize::MAX);
    let (wifi, wifi_log) = TestLink::new(ChannelKind::WifiDirect, 1500, usize::MAX);
    let router = Router::new(
        vec![Arc::new(wifi), Arc::new(bluetooth)],
        RoutePolicy::new([ChannelKind::Bluetooth, ChannelKind::WifiDirect]),
    );

    let delivery = router.send(&peer(), b"ciphertext").await.expect("delivery");

    assert_eq!(delivery.channel, ChannelKind::Bluetooth);
    assert!(!delivery.migrated());
    assert_eq!(bluetooth_log.lock().await.len(), 1);
    assert!(wifi_log.lock().await.is_empty());
}

#[tokio::test]
async fn keeps_the_other_channels_alive_for_the_same_peer() {
    let (bluetooth, bluetooth_log) = TestLink::new(ChannelKind::Bluetooth, 64, 2);
    let (wifi, wifi_log) = TestLink::new(ChannelKind::WifiDirect, 1500, usize::MAX);
    let router = Router::new(
        vec![Arc::new(bluetooth), Arc::new(wifi)],
        RoutePolicy::new([ChannelKind::Bluetooth, ChannelKind::WifiDirect]),
    );

    router
        .send(&peer(), b"first")
        .await
        .expect("over bluetooth");
    assert_eq!(
        router.live_channels(&peer()).await,
        vec![ChannelKind::Bluetooth, ChannelKind::WifiDirect],
        "using one channel does not close the others"
    );

    router
        .send_batch(&peer(), &frames(3))
        .await
        .expect("wifi takes over");

    assert_eq!(
        bluetooth_log.lock().await.len(),
        2,
        "one send plus one accepted frame"
    );
    assert_eq!(
        wifi_log.lock().await.len(),
        2,
        "the remaining frames moved to wifi"
    );
}

#[tokio::test]
async fn migrates_the_frames_still_in_flight_when_a_channel_dies() {
    let (bluetooth, bluetooth_log) = TestLink::new(ChannelKind::Bluetooth, 64, 2);
    let (wifi, wifi_log) = TestLink::new(ChannelKind::WifiDirect, 1500, usize::MAX);
    let router = Router::new(
        vec![Arc::new(bluetooth), Arc::new(wifi)],
        RoutePolicy::new([ChannelKind::Bluetooth, ChannelKind::WifiDirect]),
    );

    let batch = frames(4);
    let delivery = router.send_batch(&peer(), &batch).await.expect("migrated");

    assert_eq!(delivery.channel, ChannelKind::WifiDirect);
    assert_eq!(
        delivery.frames(),
        batch.len(),
        "every frame is accounted for exactly once, across both channels"
    );
    assert_eq!(delivery.migrations.len(), 1);
    assert_eq!(delivery.migrations[0].from, ChannelKind::Bluetooth);
    assert_eq!(delivery.migrations[0].to, ChannelKind::WifiDirect);
    assert_eq!(delivery.migrations[0].frames, 2);

    let delivered: Vec<Vec<u8>> = {
        let mut all = bluetooth_log.lock().await.clone();
        all.extend(wifi_log.lock().await.clone());
        all
    };
    assert_eq!(delivered, batch, "the peer receives every frame, in order");
    assert_eq!(
        router.live_channels(&peer()).await,
        vec![ChannelKind::WifiDirect],
        "the dead channel is not chosen again for this peer"
    );
}

#[tokio::test]
async fn a_local_link_only_router_never_needs_the_internet() {
    let (lora, lora_log) = TestLink::new(ChannelKind::Lora, 51, usize::MAX);
    let router = Router::new(vec![Arc::new(lora)], RoutePolicy::new([ChannelKind::Lora]));

    let delivery = router
        .send(&peer(), &[0xab; 40])
        .await
        .expect("local delivery");

    assert_eq!(delivery.channel, ChannelKind::Lora);
    assert!(
        router
            .capabilities()
            .iter()
            .all(|cap| !cap.requires_internet())
    );
    assert_eq!(lora_log.lock().await.len(), 1);
}

#[tokio::test]
async fn an_oversized_payload_is_not_treated_as_a_dead_channel() {
    let (lora, lora_log) = TestLink::new(ChannelKind::Lora, 51, usize::MAX);
    let router = Router::new(vec![Arc::new(lora)], RoutePolicy::new([ChannelKind::Lora]));

    let error = router.send(&peer(), &[0u8; 52]).await.err();

    assert!(matches!(
        error,
        Some(meshline_transport::ChannelError::TooLarge { .. })
    ));
    assert_eq!(
        router.live_channels(&peer()).await,
        vec![ChannelKind::Lora],
        "a payload problem must not kill the link"
    );
    assert!(lora_log.lock().await.is_empty());
}
