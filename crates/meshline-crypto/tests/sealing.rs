// SPDX-License-Identifier: GPL-3.0-or-later
//! 元数据封装的行为测试（ADR-0009）。
//!
//! 证明的安全性质：
//! - 封好的信封里找不到明文发送方、收件人或精确时间戳：这些字段都在内层，外层只有标签。
//! - 长度只取决于档位：同一档内正文从 1 字节到档位容量，封出来的长度完全相同。
//! - 七个固定档位逐一往返成功，第 8 档（超出 4096 KiB）被拒绝并指向文件存储路径。
//! - 时间只以 1 小时桶出现；同一桶内的两次发送在外层看起来一样。
//! - 填充是 CSPRNG 字节而非零，同一正文两次封装字节不同。
//! - 只有持有同一份共享密钥的收件设备能打开；头部任一字节被改动都会失败。

mod common;

use common::{Fixture, stranger};
use meshline_crypto::seal::bucket::{BUCKETS, spills_to_storage};
use meshline_crypto::seal::envelope::{HEADER_LEN, MAX_PAYLOAD_OFFSET, bucket_for_payload};
use meshline_crypto::seal::{MetadataOpener, MetadataSealer, payload_capacity};
use meshline_crypto::session::PeerTrust;
use meshline_crypto::{EnvelopeFields, Opener, PrekeyBundle, Sealer, SessionHello, SharedSecret};

const NOW: u64 = 1_700_000_123_456;

struct Pair {
    alice: Fixture,
    bob: Fixture,
    alice_secret: SharedSecret,
    bob_secret: SharedSecret,
}

fn pair() -> Pair {
    let alice = Fixture::new();
    let bob = Fixture::with_seed(1);
    let bundle = PrekeyBundle::issue_with_nonce(bob.identity.public(), &bob.laptop, NOW, [1u8; 16]);
    let bob_contact = bob.contact("bob");
    let alice_contact = alice.contact("alice");
    let bob_trust = PeerTrust::new(&bob_contact, &bob.registry, NOW);
    let alice_trust = PeerTrust::new(&alice_contact, &alice.registry, NOW);
    let (initiator, hello) = SessionHello::initiate(
        alice.identity.public(),
        &alice.phone,
        &bundle,
        &bob_trust,
        NOW,
    )
    .expect("initiate");
    let responder = hello
        .accept(bob.identity.public(), &bob.laptop, &alice_trust)
        .expect("accept");
    Pair {
        alice_secret: initiator.sealing_secret(),
        bob_secret: responder.sealing_secret(),
        alice,
        bob,
    }
}

fn fields(pair: &Pair, sent_at_ms: u64) -> EnvelopeFields {
    EnvelopeFields {
        sender: pair.alice.identity.id(),
        recipient: pair.bob.identity.id(),
        sent_at_ms,
    }
}

fn seal(pair: &Pair, sent_at_ms: u64, payload: &[u8]) -> Vec<u8> {
    Sealer::new(
        pair.alice.identity.public(),
        &pair.alice.phone,
        pair.bob.identity.public(),
        pair.bob.laptop.public(),
        &pair.alice_secret,
    )
    .seal(&fields(pair, sent_at_ms), payload)
    .expect("seal")
}

fn opener(pair: &Pair) -> Opener<'_> {
    Opener::new(
        pair.bob.identity.public(),
        &pair.bob.laptop,
        &pair.bob_secret,
    )
}

#[test]
fn the_envelope_round_trips_and_authenticates_the_sender() {
    let pair = pair();
    let sealed = seal(&pair, NOW, b"meet at noon");
    let opened = opener(&pair).open(&sealed).expect("open");

    assert_eq!(opened.fields().sender, pair.alice.identity.id());
    assert_eq!(opened.fields().recipient, pair.bob.identity.id());
    assert_eq!(opened.fields().sent_at_ms, NOW);
    assert_eq!(opened.payload(), b"meet at noon");
    opened
        .authenticate(pair.alice.phone.public().descriptor())
        .expect("sender device signature");
    assert!(
        opened
            .authenticate(pair.alice.laptop.public().descriptor())
            .is_err(),
        "另一个设备的描述不能冒充发送方"
    );
}

#[test]
fn the_sealed_bytes_carry_no_plaintext_metadata() {
    let pair = pair();
    let sealed = seal(&pair, NOW, b"payload");
    assert!(!contains(&sealed, pair.alice.identity.id().as_bytes()));
    assert!(!contains(&sealed, pair.bob.identity.id().as_bytes()));
    assert!(!contains(&sealed, &NOW.to_be_bytes()));
    assert!(!contains(&sealed, b"payload"));
    assert!(!contains(&sealed, pair.alice.phone.id().as_bytes()));
}

#[test]
fn length_depends_only_on_the_bucket_index() {
    let pair = pair();
    for (class, size) in BUCKETS.iter().enumerate() {
        let capacity = payload_capacity(class).expect("class exists");
        // 档位只由正文长度决定，边界是干净的：上一档容量 + 1 就进本档。
        let floor = if class == 0 {
            1
        } else {
            payload_capacity(class - 1).expect("previous class exists") + 1
        };
        for payload_len in [floor, (floor + capacity) / 2, capacity] {
            let sealed = seal(&pair, NOW, &vec![0x5a; payload_len]);
            assert_eq!(
                sealed.len(),
                *size,
                "第 {class} 档的 {payload_len} 字节正文应落在该档"
            );
        }
    }
}

#[test]
fn every_bucket_index_opens_at_the_receiver() {
    let pair = pair();
    for (class, size) in BUCKETS.iter().enumerate() {
        let payload = vec![class as u8; payload_capacity(class).expect("class exists")];
        let sealed = seal(&pair, NOW, &payload);
        assert_eq!(sealed.len(), *size);
        let opened = opener(&pair).open(&sealed).expect("open");
        assert_eq!(
            opened.payload(),
            payload.as_slice(),
            "第 {class} 档往返一致"
        );
        assert_eq!(opened.fields().sent_at_ms, NOW);
        opened
            .authenticate(pair.alice.phone.public().descriptor())
            .expect("sender authenticates at every size");
    }
}

#[test]
fn the_eighth_class_is_the_storage_path() {
    let pair = pair();
    let capacity = payload_capacity(BUCKETS.len() - 1).expect("class exists");
    assert!(spills_to_storage(*BUCKETS.last().expect("non-empty") + 1));
    let oversized = vec![0u8; capacity + 1];
    assert!(
        Sealer::new(
            pair.alice.identity.public(),
            &pair.alice.phone,
            pair.bob.identity.public(),
            pair.bob.laptop.public(),
            &pair.alice_secret,
        )
        .seal(&fields(&pair, NOW), &oversized)
        .is_err(),
        "第 8 档必须改走文件存储，而不是伪造更大的信封"
    );
}

#[test]
fn timestamps_are_coarsened_to_one_hour() {
    let pair = pair();
    let hour_start = NOW / 3_600_000 * 3_600_000;
    let first = seal(&pair, hour_start + 1, b"x");
    let soon = seal(&pair, hour_start + 3_599_999, b"x");
    let later = seal(&pair, hour_start + 3_600_000, b"x");
    let bucket_at = HEADER_LEN - 4 - 24 - 48..HEADER_LEN - 24 - 48;
    assert_eq!(
        first[bucket_at.clone()],
        soon[bucket_at.clone()],
        "同一小时桶内取值一致"
    );
    assert_ne!(
        first[bucket_at.clone()],
        later[bucket_at],
        "跨桶后时间桶取值变化"
    );
    assert_eq!(first.len(), later.len());
}

#[test]
fn padding_is_random_so_identical_messages_differ() {
    let pair = pair();
    let first = seal(&pair, NOW, b"same");
    let second = seal(&pair, NOW, b"same");
    assert_ne!(first, second, "同样的正文两次封装必须字节不同");
}

#[test]
fn only_the_addressed_device_with_the_right_secret_can_open() {
    let pair = pair();
    let sealed = seal(&pair, NOW, b"secret");
    let intruder = stranger(9);
    let bundle = PrekeyBundle::issue_with_nonce(
        pair.bob.identity.public(),
        &pair.bob.laptop,
        NOW,
        [3u8; 16],
    );
    let bob_contact = pair.bob.contact("bob");
    let bob_trust = PeerTrust::new(&bob_contact, &pair.bob.registry, NOW);
    let (intruder_session, _hello) = SessionHello::initiate(
        intruder.public(),
        &pair.alice.phone,
        &bundle,
        &bob_trust,
        NOW,
    )
    .expect("initiate");
    let intruder_secret = intruder_session.sealing_secret();
    let wrong = Opener::new(
        pair.bob.identity.public(),
        &pair.bob.laptop,
        &intruder_secret,
    );
    assert!(wrong.open(&sealed).is_err());

    let wrong_device = Opener::new(
        pair.bob.identity.public(),
        &pair.alice.phone,
        &pair.bob_secret,
    );
    assert!(wrong_device.open(&sealed).is_err());
}

#[test]
fn every_header_byte_flip_is_detected() {
    let pair = pair();
    let sealed = seal(&pair, NOW, b"payload");
    for index in 0..HEADER_LEN {
        let mut mutated = sealed.clone();
        mutated[index] ^= 0x01;
        assert!(
            opener(&pair).open(&mutated).is_err(),
            "第 {index} 字节被改动后仍被接受"
        );
    }
    let mut body = sealed.clone();
    let target = body.len() - 5;
    body[target] ^= 0x01;
    assert!(opener(&pair).open(&body).is_err());
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

#[test]
fn the_payload_offset_and_padding_span_the_whole_bucket() {
    let pair = pair();
    let capacity = payload_capacity(0).expect("smallest bucket exists");

    // 同一档内正文长度从 1 到容量，外层长度必须恒为 1 KiB：差额全部由填充吸收。
    let mut sampled = 0;
    for step in 0..=24 {
        let payload_len = 1 + (capacity - 1) * step / 24;
        let sealed = seal(&pair, NOW, &vec![0x33; payload_len]);
        assert_eq!(sealed.len(), 1024, "正文 {} 字节", payload_len);
        let opened = opener(&pair).open(&sealed).expect("open");
        assert_eq!(opened.payload().len(), payload_len);
        assert!(opened.padding_offset() <= MAX_PAYLOAD_OFFSET);
        sampled += 1;
    }
    assert_eq!(sampled, 25);

    // 偏移必须真的在 0–64 之间取值，而不是恒为零；空的正文字节全是填充。
    let mut offsets = std::collections::BTreeSet::new();
    for _ in 0..160 {
        let sealed = seal(&pair, NOW, b"x");
        let opened = opener(&pair).open(&sealed).expect("open");
        assert!(opened.padding_offset() <= MAX_PAYLOAD_OFFSET);
        offsets.insert(opened.padding_offset());
    }
    assert!(
        offsets.len() > 20,
        "偏移应当随机分布，实际只有 {} 种取值",
        offsets.len()
    );
    assert!(*offsets.iter().next().expect("non-empty") <= 4);
    assert!(*offsets.iter().next_back().expect("non-empty") >= 60);
}

#[test]
fn the_outer_tag_rotates_with_the_hour() {
    // ADR-0009 §1：外层邮箱键按小时轮换，跨小时不可关联。
    let pair = pair();
    const HOUR_MS: u64 = 3_600_000;
    let first = seal(&pair, NOW, b"same");
    let same_hour = seal(&pair, NOW + 60_000, b"same");
    let next_hour = seal(&pair, NOW + HOUR_MS, b"same");

    // 外层头布局固定：版本 1 + 档位 1 + 标签 8 + 时间桶 4 ……，标签落在 [2..10]。
    assert_eq!(first[2..10], same_hour[2..10]);
    assert_ne!(
        first[2..10],
        next_hour[2..10],
        "跨小时的信封外层标签必须不同"
    );

    for sealed in [&first, &same_hour, &next_hour] {
        let opened = opener(&pair).open(sealed).expect("所有小时桶都应能解开");
        assert_eq!(opened.payload(), b"same");
    }
}

#[test]
fn the_bucket_is_a_function_of_the_payload_length() {
    // 随机偏移只改变填充分布，不能改变档位：否则同一长度的信封会时而 1 KiB、时而 4 KiB。
    for class in 0..4 {
        let capacity = payload_capacity(class).expect("known class");
        assert_eq!(
            bucket_for_payload(capacity).expect("fits"),
            (class, BUCKETS[class])
        );
        assert_eq!(
            bucket_for_payload(capacity + 1).expect("fits next"),
            (class + 1, BUCKETS[class + 1])
        );
    }
    let pair = pair();
    let capacity = payload_capacity(0).expect("smallest bucket exists");
    for _ in 0..24 {
        let sealed = seal(&pair, NOW, &vec![0x5a; capacity]);
        assert_eq!(sealed.len(), BUCKETS[0]);
    }
    // 越过容量一个字节就必须换档；若档位跟着实际偏移走，这里会时而 1 KiB、时而 4 KiB。
    for _ in 0..24 {
        let sealed = seal(&pair, NOW, &vec![0x5a; capacity + 1]);
        assert_eq!(sealed.len(), BUCKETS[1]);
    }
}
