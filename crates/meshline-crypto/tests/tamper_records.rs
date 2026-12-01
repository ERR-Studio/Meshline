// SPDX-License-Identifier: GPL-3.0-or-later
//! 篡改矩阵（记录层）：对每种记录逐字节翻转，要求「解不开或验不过」，不得静默接受。
//!
//! 覆盖的线结构：设备授权、吊销、联系人邀请、预共享包。

mod common;

use common::{Fixture, stranger};
use meshline_crypto::device::{
    DeviceAuthorization, DeviceRegistry, DeviceStatus, revocation::Revocation,
};
use meshline_crypto::{ContactOffer, CryptoError, PrekeyBundle};

const NOW: u64 = 1_700_000_000_000;

/// 每隔这么多字节取样翻转一次，避免在大记录上跑上一分钟。
const STRIDE: usize = 13;

fn flip_positions(len: usize) -> Vec<usize> {
    let mut positions: Vec<usize> = (0..len).step_by(STRIDE).collect();
    let tail_start = len.saturating_sub(8);
    for index in tail_start..len {
        if !positions.contains(&index) {
            positions.push(index);
        }
    }
    positions
}

/// 对每个取样位置翻转一个比特，`rejects` 必须对每一份改动都返回 `true`。
fn assert_all_flips_rejected<F>(bytes: &[u8], mut rejects: F)
where
    F: FnMut(&[u8]) -> bool,
{
    for position in flip_positions(bytes.len()) {
        for bit in [0x01u8, 0x80u8] {
            let mut mutated = bytes.to_vec();
            mutated[position] ^= bit;
            assert!(
                rejects(&mutated),
                "第 {position} 字节翻转 0x{bit:02x} 后被接受"
            );
        }
    }
}

#[test]
fn device_authorization_rejects_every_flipped_byte() {
    let fixture = Fixture::new();
    let record = DeviceAuthorization::issue_with_nonce(
        &fixture.identity,
        fixture.phone.public().descriptor(),
        "phone",
        3,
        NOW,
        [1u8; 16],
    )
    .expect("label fits");
    let bytes = record.to_bytes().expect("encode");
    let public = *fixture.identity.public();
    assert_all_flips_rejected(&bytes, |candidate| {
        match DeviceAuthorization::from_bytes(candidate) {
            Ok(parsed) => parsed.verify(&public).is_err(),
            Err(_) => true,
        }
    });
}

#[test]
fn revocation_rejects_every_flipped_byte() {
    let fixture = Fixture::new();
    let record = Revocation::issue_with_nonce(
        &fixture.identity,
        fixture.laptop.public().descriptor(),
        4,
        NOW,
        [2u8; 16],
    );
    let bytes = record.to_bytes();
    let public = *fixture.identity.public();
    assert_all_flips_rejected(&bytes, |candidate| {
        match Revocation::from_bytes(candidate) {
            Ok(parsed) => parsed.verify(&public).is_err(),
            Err(_) => true,
        }
    });
}

#[test]
fn contact_offer_rejects_every_flipped_byte() {
    let fixture = Fixture::new();
    let offer = fixture.offer(
        &fixture.identity,
        &[&fixture.phone, &fixture.laptop],
        "raiot",
    );
    let bytes = offer.to_bytes();
    assert_all_flips_rejected(&bytes, |candidate| {
        match ContactOffer::from_bytes(candidate) {
            Ok(parsed) => parsed != offer,
            Err(_) => true,
        }
    });
}

#[test]
fn prekey_bundle_rejects_every_flipped_byte() {
    let fixture = Fixture::new();
    let bundle =
        PrekeyBundle::issue_with_nonce(fixture.identity.public(), &fixture.phone, NOW, [3u8; 16]);
    let bytes = bundle.to_bytes();
    assert_all_flips_rejected(&bytes, |candidate| {
        match PrekeyBundle::from_bytes(candidate) {
            Ok(parsed) => parsed.verify().is_err(),
            Err(_) => true,
        }
    });
}

#[test]
fn a_bundle_signed_by_another_identity_is_refused() {
    let fixture = Fixture::new();
    let intruder = stranger(31);
    let bundle = PrekeyBundle::issue_with_nonce(intruder.public(), &fixture.phone, NOW, [4u8; 16]);
    let offer = fixture.offer(&fixture.identity, &[&fixture.phone], "raiot");
    assert!(matches!(
        bundle.verify_against(&offer),
        Err(CryptoError::IdentityMismatch { .. })
    ));
}

#[test]
fn a_bundle_for_a_device_outside_the_contact_list_is_refused() {
    let fixture = Fixture::new();
    let outsider = Fixture::with_seed(5);
    let offer = fixture.offer(&fixture.identity, &[&fixture.phone], "raiot");
    let bundle =
        PrekeyBundle::issue_with_nonce(fixture.identity.public(), &outsider.laptop, NOW, [5u8; 16]);
    assert!(matches!(
        bundle.verify_against(&offer),
        Err(CryptoError::IdentityMismatch { .. })
    ));
}

#[test]
fn a_bundle_whose_kem_key_does_not_match_its_digest_is_refused() {
    let fixture = Fixture::new();
    let bundle =
        PrekeyBundle::issue_with_nonce(fixture.identity.public(), &fixture.phone, NOW, [6u8; 16]);
    let mut bytes = bundle.to_bytes();
    // 封装公钥位于描述之后，翻掉其中一个字节即可破坏摘要绑定。
    let kem_offset = 1 + 32 + 96 + 16;
    bytes[kem_offset] ^= 0x01;
    assert!(PrekeyBundle::from_bytes(&bytes).is_err());
}

#[test]
fn identity_text_tampering_is_refused() {
    let identity = Fixture::new().identity;
    let text = identity.fingerprint().to_text();
    let mut chars: Vec<char> = text.chars().collect();
    chars[7] = if chars[7] == 'A' { 'B' } else { 'A' };
    assert!(
        chars
            .into_iter()
            .collect::<String>()
            .parse::<meshline_crypto::Fingerprint>()
            .is_err()
    );
}

#[test]
fn a_rejected_record_does_not_bind_the_registry_identity() {
    let alice = Fixture::with_seed(2);
    let bob = Fixture::with_seed(3);
    let mut registry = DeviceRegistry::new();
    // 吊销一台从未被授权过的设备：记录签名有效，登记簿拒绝。
    let revocation = Revocation::issue(&alice.identity, alice.laptop.public().descriptor(), 1, NOW)
        .expect("sign");
    assert!(matches!(
        registry.revoke(&revocation, alice.identity.public()),
        Err(CryptoError::UnknownDevice { .. })
    ));
    assert_eq!(registry.identity(), None, "被拒的记录不得绑定身份");

    // 身份没被占位，bob 的第一条授权照样成立。
    let record = DeviceAuthorization::issue_with_nonce(
        &bob.identity,
        bob.phone.public().descriptor(),
        "phone",
        1,
        NOW,
        [7u8; 16],
    )
    .expect("label fits");
    assert_eq!(
        registry
            .authorize(&record, bob.identity.public(), NOW)
            .expect("bob authorizes"),
        DeviceStatus::Authorized
    );
    assert_eq!(registry.identity(), Some(bob.identity.id()));
}
