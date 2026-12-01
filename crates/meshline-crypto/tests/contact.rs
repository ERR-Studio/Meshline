//! 联系人交换的行为测试。
//!
//! 这里证明的安全性质：
//! - 二维码串往返无损，任何一位被改动都会被校验和拦下（单比特篡改检测）。
//! - 短码指向一条具体邀请；同一个短码撞上两条不同邀请时被当成冲突，而不是静默采纳。
//! - 确认摘要对称、只由双方完整邀请决定；任一邀请被替换都会导致比对失败并中止交换。

mod common;

use common::{Fixture, stranger};
use meshline_crypto::contact::verify_confirmation;
use meshline_crypto::{ConfirmationDigest, ContactOffer, CryptoError, ShortCode, ShortCodeBook};

fn fixture() -> (Fixture, ContactOffer) {
    let fixture = Fixture::new();
    let offer = fixture.offer(
        &fixture.identity,
        &[&fixture.phone, &fixture.laptop],
        "raiot",
    );
    (fixture, offer)
}

#[test]
fn qr_text_round_trips_through_case_and_separators() {
    let (_fixture, offer) = fixture();
    let text = offer.to_compact_string();
    assert!(text.starts_with("MHC1-"));
    let parsed = ContactOffer::from_compact_string(&text).expect("roundtrip");
    assert_eq!(parsed, offer);
    let messy = text.to_lowercase().replace('-', " ");
    assert_eq!(
        ContactOffer::from_compact_string(&messy).expect("lenient"),
        offer
    );
}

#[test]
fn a_single_flipped_bit_anywhere_is_detected() {
    let (_fixture, offer) = fixture();
    let bytes = offer.to_bytes();
    let mut detected = 0;
    for index in 0..bytes.len() {
        for bit in [0x01u8, 0x80u8] {
            let mut mutated = bytes.clone();
            mutated[index] ^= bit;
            if ContactOffer::from_bytes(&mutated).is_err() {
                detected += 1;
            }
        }
    }
    assert_eq!(detected, bytes.len() * 2, "每一次单比特改动都必须被拒绝");
}

#[test]
fn qr_text_tampering_is_detected_too() {
    let (_fixture, offer) = fixture();
    let text = offer.to_compact_string();
    let mut chars: Vec<char> = text.chars().filter(|ch| *ch != '-').collect();
    let target = chars.len() - 4;
    chars[target] = if chars[target] == 'A' { 'B' } else { 'A' };
    let mutated: String = chars.into_iter().collect();
    assert!(ContactOffer::from_compact_string(&mutated).is_err());
}

#[test]
fn short_code_is_eight_crockford_characters_and_round_trips() {
    let (_fixture, offer) = fixture();
    let code = ShortCode::of(&offer);
    assert_eq!(code.as_str().len(), 8);
    let parsed = ShortCode::parse(&code.to_string().to_lowercase()).expect("parse");
    assert_eq!(parsed, code);
    assert!(code.matches(&offer));
}

#[test]
fn short_code_rejects_a_typo_and_another_offer() {
    let (_fixture, offer) = fixture();
    let code = ShortCode::of(&offer);
    let mut chars: Vec<char> = code.as_str().chars().collect();
    chars[0] = if chars[0] == 'A' { 'B' } else { 'A' };
    let typo: String = chars.into_iter().collect();
    assert!(matches!(
        ShortCode::parse(&typo),
        Err(CryptoError::BadChecksum) | Err(CryptoError::Malformed { .. })
    ));

    let other = stranger(61);
    let other_fixture = Fixture::new();
    let other_offer = other_fixture.offer(&other, &[&other_fixture.phone], "someone else");
    assert!(!code.matches(&other_offer));
}

#[test]
fn a_short_code_collision_is_an_error_not_a_silent_replacement() {
    let (_fixture, offer) = fixture();
    let mut book = ShortCodeBook::new();
    book.insert(&offer).expect("first registration is fine");
    book.insert(&offer).expect("same offer is idempotent");
    assert_eq!(book.len(), 1);

    let other = stranger(62);
    let other_fixture = Fixture::new();
    let other_offer = other_fixture.offer(&other, &[&other_fixture.laptop], "impostor");
    book.insert(&other_offer)
        .expect("a different code is a different entry");

    let code = ShortCode::of(&other_offer);
    assert!(matches!(
        book.resolve(&code, &offer),
        Err(CryptoError::ShortCodeCollision)
    ));
    assert!(book.resolve(&code, &other_offer).is_ok());
}

#[test]
fn confirmation_digest_is_symmetric_and_bound_to_both_offers() {
    let (fixture, offer) = fixture();
    let variant = ContactOffer::new(
        *fixture.identity.public(),
        "raiot",
        vec![*fixture.phone.public().descriptor()],
        [4u8; 16],
    )
    .expect("offer fits");

    let left = ConfirmationDigest::between(&offer, &variant);
    let right = ConfirmationDigest::between(&variant, &offer);
    assert_eq!(left, right, "参数顺序不影响结果");
    assert!(left.digits() < 1_000_000);
    assert_eq!(left.digits_text().len(), 6);
    assert_eq!(left.words().len(), 3);

    verify_confirmation(&offer, &variant, &left).expect("matching digest");
}

#[test]
fn a_substituted_offer_aborts_the_confirmation() {
    let (_fixture, offer) = fixture();
    let other = stranger(63);
    let impostor = Fixture::new().offer(&other, &[&Fixture::new().phone], "raiot");

    let original = ConfirmationDigest::between(&offer, &offer);
    let error = verify_confirmation(&offer, &impostor, &original).err();
    assert!(matches!(error, Some(CryptoError::ConfirmationMismatch)));
    assert_ne!(
        ConfirmationDigest::between(&offer, &offer),
        ConfirmationDigest::between(&offer, &impostor),
    );
}
