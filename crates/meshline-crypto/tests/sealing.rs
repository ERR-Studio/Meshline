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
use meshline_crypto::seal::envelope::HEADER_LEN;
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
        // 该档的下界是上一档容量 + 1，上界正好是容量；中间再取一半。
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
