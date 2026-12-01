//! 元数据封装的行为测试。
//!
//! 证明的安全性质：
//! - 封好的信封里找不到明文发送方、收件人或精确时间戳：这些字段都在内层，外层只有标签。
//! - 长度落在固定档位：同一档内长度完全相同，转发节点无法据长度区分正文大小。
//! - 时间只以 5 分钟桶出现，同一桶内的两次发送在外层看起来一样。
//! - 只有被指定的收件设备能打开；头部任一字节被改动都会失败。
//! - 内层签名让收件人能用联系人里的公钥确认「谁发的」。

mod common;

use common::{Fixture, stranger};
use meshline_crypto::seal::envelope::HEADER_LEN;
use meshline_crypto::seal::{MetadataOpener, MetadataSealer, payload_capacity};
use meshline_crypto::{EnvelopeFields, Opener, Sealer};

const NOW: u64 = 1_700_000_123_456;

struct Pair {
    alice: Fixture,
    bob: Fixture,
}

fn pair() -> Pair {
    Pair {
        alice: Fixture::new(),
        bob: Fixture::with_seed(1),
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
    let sealer = Sealer::new(
        pair.alice.identity.public(),
        &pair.alice.phone,
        pair.bob.identity.public(),
        pair.bob.laptop.public(),
    );
    sealer
        .seal(&fields(pair, sent_at_ms), payload)
        .expect("seal")
}

#[test]
fn the_envelope_round_trips_and_authenticates_the_sender() {
    let pair = pair();
    let sealed = seal(&pair, NOW, b"meet at noon");
    let opener = Opener::new(pair.bob.identity.public(), &pair.bob.laptop);
    let opened = opener.open(&sealed).expect("open");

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
    let sender = pair.alice.identity.id();
    let recipient = pair.bob.identity.id();

    assert!(
        !contains(&sealed, sender.as_bytes()),
        "发送方身份不能明文出现"
    );
    assert!(
        !contains(&sealed, recipient.as_bytes()),
        "收件人身份不能明文出现"
    );
    assert!(
        !contains(&sealed, &NOW.to_be_bytes()),
        "精确时间不能明文出现"
    );
    assert!(!contains(&sealed, b"payload"), "正文不能明文出现");
    assert!(
        !contains(&sealed, pair.alice.phone.id().as_bytes()),
        "发送设备标识不能明文出现"
    );
}

#[test]
fn length_only_reveals_the_bucket() {
    let pair = pair();
    let small = seal(&pair, NOW, b"a");
    let larger = seal(&pair, NOW + 1_000, &[7u8; 200]);
    assert_eq!(small.len(), larger.len(), "同一档内长度完全相同");
    assert_eq!(small.len(), 2048);

    let capacity = payload_capacity(0).expect("smallest bucket exists");
    let big = seal(&pair, NOW, &vec![9u8; capacity + 1]);
    assert_eq!(big.len(), 8192, "跨档时长度按固定档位增长");
}

#[test]
fn timestamps_are_coarsened_to_five_minutes() {
    let pair = pair();
    let first = seal(&pair, NOW, b"x");
    let soon = seal(&pair, NOW + 60_000, b"x");
    let later = seal(&pair, NOW + 600_000, b"x");
    let bucket_at = HEADER_LEN - 4..HEADER_LEN;
    assert_eq!(
        first[bucket_at.clone()],
        soon[bucket_at.clone()],
        "同一时间桶内取值一致"
    );
    assert_ne!(
        first[bucket_at.clone()],
        later[bucket_at],
        "跨桶后时间桶取值变化"
    );
    assert_eq!(first.len(), soon.len());
    assert_eq!(first.len(), later.len());
}

#[test]
fn only_the_addressed_device_can_open() {
    let pair = pair();
    let sealed = seal(&pair, NOW, b"secret");
    let wrong = Opener::new(pair.bob.identity.public(), &pair.alice.phone);
    assert!(wrong.open(&sealed).is_err());

    let outsider = stranger(9);
    let stranger_opener = Opener::new(outsider.public(), &pair.bob.phone);
    assert!(stranger_opener.open(&sealed).is_err());
}

#[test]
fn every_header_byte_flip_is_detected() {
    let pair = pair();
    let sealed = seal(&pair, NOW, b"payload");
    let opener = Opener::new(pair.bob.identity.public(), &pair.bob.laptop);
    for index in 0..sealed.len() {
        let mut mutated = sealed.clone();
        mutated[index] ^= 0x01;
        assert!(
            opener.open(&mutated).is_err(),
            "第 {index} 字节被改动后仍被接受"
        );
    }
}

#[test]
fn a_flipped_payload_byte_fails_the_authentication() {
    let pair = pair();
    let sealed = seal(&pair, NOW, b"payload");
    let opener = Opener::new(pair.bob.identity.public(), &pair.bob.laptop);
    let mut mutated = sealed.clone();
    let target = mutated.len() - 5;
    mutated[target] ^= 0x01;
    assert!(opener.open(&mutated).is_err());
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}
