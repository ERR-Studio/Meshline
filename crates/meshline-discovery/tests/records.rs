// SPDX-License-Identifier: GPL-3.0-or-later
//! 记录的自校验（ADR-0012 第 2 节：全部签名、全部带 TTL）。
//!
//! 这一组测试专门证明「把记录搬到别的键下、改一个字节、或者拖过有效期」都会在读取侧失效——
//! 不需要任何外部目录来判断一条记录是否可信。

mod support;

use std::time::Duration;

use meshline_discovery::key::{DayBucket, RecordKey};
use meshline_discovery::record::{ChannelInfo, PeerInfo};
use meshline_discovery::{DiscoveryError, Key, Payload, Record, RecordKind};
use proptest::prelude::*;
use support::now_seconds;

fn peer_payload() -> Payload {
    Payload::Peer(PeerInfo {
        addresses: vec!["/ip4/198.51.100.7/tcp/4001".to_owned()],
        observed: vec!["/ip4/203.0.113.9/tcp/1234".to_owned()],
        next_punch_at: 1_700_000_100,
    })
}

#[test]
fn a_sealed_record_round_trips_and_verifies() {
    let key = Key::generate().expect("randomness");
    let now = now_seconds();
    let record = Record::seal(peer_payload(), now, &key).expect("seals");
    let encoded = record.encode().expect("encodes");
    let decoded = Record::decode(&encoded).expect("decodes");
    assert_eq!(decoded, record);
    decoded.verify(now).expect("verifies");
    assert_eq!(decoded.key(), RecordKey::peer(&key.public()));
}

#[test]
fn a_record_moved_to_another_key_fails_verification() {
    let key = Key::generate().expect("randomness");
    let now = now_seconds();
    let record = Record::seal(peer_payload(), now, &key).expect("seals");
    let mut bytes = record.encode().expect("encodes");
    // 布局是 版本(1) 类型(1) 键长度(2) 键(32)…，所以键的第一个字节在下标 4。
    bytes[4] ^= 0xff;
    let moved = Record::decode(&bytes).expect("the structure is still readable");
    assert!(matches!(
        moved.verify(now),
        Err(DiscoveryError::KeyMismatch { .. })
    ));
}

#[test]
fn a_tampered_payload_fails_verification() {
    let key = Key::generate().expect("randomness");
    let now = now_seconds();
    let record = Record::seal(peer_payload(), now, &key).expect("seals");
    let mut bytes = record.encode().expect("encodes");
    let last = bytes.len() - 1;
    bytes[last] ^= 0x01;
    if let Ok(tampered) = Record::decode(&bytes) {
        assert!(
            tampered.verify(now).is_err(),
            "a flipped byte invalidates the signature"
        );
    }
}

#[test]
fn a_record_issued_in_the_future_is_not_accepted() {
    let key = Key::generate().expect("randomness");
    let now = now_seconds();
    let later = now + meshline_discovery::record::MAX_CLOCK_SKEW + 60;
    let record = Record::seal(peer_payload(), later, &key).expect("seals");
    assert!(matches!(
        record.verify(now),
        Err(DiscoveryError::Expired { .. })
    ));
    // 时钟小幅前偏仍然接受：两台机器的时钟不可能完全一致。
    let slightly = Record::seal(peer_payload(), now + 30, &key).expect("seals");
    slightly.verify(now).expect("within the skew tolerance");
}

#[test]
fn a_record_past_its_expiry_is_not_live() {
    let key = Key::generate().expect("randomness");
    let issued = now_seconds();
    let record = Record::seal(peer_payload(), issued, &key).expect("seals");
    assert!(record.is_live(issued));
    let after = record.expires_at() + 1;
    assert!(!record.is_live(after));
    assert!(matches!(
        record.verify(after),
        Err(DiscoveryError::Expired { .. })
    ));
}

#[test]
fn a_ttl_above_the_type_ceiling_is_refused_at_sealing() {
    let key = Key::generate().expect("randomness");
    let now = now_seconds();
    let too_long = RecordKind::Peer.max_ttl() + Duration::from_secs(1);
    assert!(matches!(
        Record::seal_with_ttl(peer_payload(), now, &key, too_long),
        Err(DiscoveryError::Expired { .. })
    ));
    assert!(matches!(
        Record::seal_with_ttl(peer_payload(), now, &key, Duration::ZERO),
        Err(DiscoveryError::Expired { .. })
    ));
}

#[test]
fn a_day_bucketed_record_is_bound_to_its_own_day() {
    let key = Key::generate().expect("randomness");
    let now = now_seconds();
    let day = DayBucket::from_unix_seconds(now);
    let record = Record::seal(
        Payload::Channel(ChannelInfo {
            channel_id: [0x21; 32],
            day: day.index(),
            body: b"descriptor".to_vec(),
        }),
        now,
        &key,
    )
    .expect("seals");
    assert_eq!(record.key(), RecordKey::channel(&[0x21; 32], day));
    assert_ne!(
        record.key(),
        RecordKey::channel(&[0x21; 32], DayBucket::from_index(day.index() + 1))
    );
    record.verify(now).expect("verifies");
}

#[test]
fn forwarding_a_record_does_not_change_its_validation() {
    // 「可被任何人转发」：记录字节原样搬走后仍然自校验，不需要转发者的签名。
    let key = Key::generate().expect("randomness");
    let now = now_seconds();
    let original = Record::seal(peer_payload(), now, &key).expect("seals");
    let forwarded = Record::decode(&original.encode().expect("encodes")).expect("decodes");
    forwarded
        .verify(now)
        .expect("a forwarded record still validates");
    assert_eq!(forwarded.signer(), original.signer());
}

proptest! {
    // 线格式解码在任意字节上都必须返回结果，不能 panic。
    #[test]
    fn decoding_arbitrary_bytes_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..256)) {
        let _ = Record::decode(&bytes);
    }

    // 只要签发者、类型与负载不变，任何被改动的字节都必须让校验失败（或者根本解不出来）。
    #[test]
    fn any_single_byte_flip_is_caught(position in 0usize..200, mask in 1u8..=255) {
        let key = Key::generate().expect("randomness");
        let now = 1_700_000_000;
        let record = Record::seal(
            Payload::Peer(PeerInfo {
                addresses: vec!["/ip4/198.51.100.7/tcp/4001".to_owned()],
                observed: Vec::new(),
                next_punch_at: 0,
            }),
            now,
            &key,
        ).expect("seals");
        let mut bytes = record.encode().expect("encodes");
        let index = position % bytes.len();
        bytes[index] ^= mask;
        if let Ok(decoded) = Record::decode(&bytes) {
            prop_assert!(decoded.verify(now).is_err());
        }
    }
}
