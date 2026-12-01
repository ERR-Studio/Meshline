// SPDX-License-Identifier: GPL-3.0-or-later
//! 身份、设备授权与吊销的行为测试。
//!
//! 这里证明的安全性质：
//! - 身份标识就是身份公钥的摘要，指纹可离线比对且校验和能挡住抄错。
//! - 未授权设备不能通过任何校验（C-DEV-1）。
//! - 吊销一台设备后，该设备签名失效，其余设备与身份本身照常（C-DEV-3）。
//! - 已交换过身份公钥的联系人不需要重新加好友：指纹在吊销前后不变。
//! - 授权记录 90 天到期后不再被接受（ADR-0006）。

mod common;

use common::{Fixture, stranger};
use meshline_crypto::device::{DeviceRegistry, DeviceStatus, revocation::Revocation};
use meshline_crypto::{CryptoError, DeviceAuthorization, Identity};

const NOW: u64 = 1_000;

#[test]
fn identity_id_is_the_digest_of_the_master_key_and_the_fingerprint_survives_revocation() {
    let mut fixture = Fixture::new();
    let before = fixture.identity.fingerprint();

    let revocation = Revocation::issue_with_nonce(
        &fixture.identity,
        fixture.phone.public().descriptor(),
        fixture.sequence(),
        2_000,
        [7u8; 16],
    );
    fixture
        .registry
        .revoke(&revocation, fixture.identity.public())
        .expect("revoke phone");

    assert_eq!(
        fixture.identity.id(),
        Identity::from_seed(&meshline_crypto::Seed::from_bytes([11u8; 32])).id()
    );
    assert_eq!(
        before,
        fixture.identity.fingerprint(),
        "联系人保存的指纹不变"
    );
    let signature = fixture.identity.sign(b"header");
    assert!(
        fixture
            .identity
            .public()
            .verify(b"header", &signature)
            .is_ok()
    );
}

#[test]
fn only_an_authorized_device_can_sign_on_behalf_of_the_identity() {
    let fixture = Fixture::new();
    let unknown =
        meshline_crypto::DeviceKeys::from_seed(&meshline_crypto::Seed::from_bytes([41u8; 32]));
    let signature = unknown.sign_challenge(b"hello");
    let error = fixture
        .registry
        .verify_device_signature(&unknown.id(), b"hello", &signature, NOW)
        .err();
    assert!(matches!(error, Some(CryptoError::UnknownDevice { .. })));
}

#[test]
fn revocation_kills_one_device_and_leaves_everything_else_valid() {
    let mut fixture = Fixture::new();
    let phone_signature = fixture.phone.sign_challenge(b"daily traffic");
    let laptop_signature = fixture.laptop.sign_challenge(b"daily traffic");
    assert!(
        fixture
            .registry
            .verify_device_signature(&fixture.phone.id(), b"daily traffic", &phone_signature, NOW)
            .is_ok()
    );

    let revocation = Revocation::issue_with_nonce(
        &fixture.identity,
        fixture.phone.public().descriptor(),
        fixture.sequence(),
        2_000,
        [8u8; 16],
    );
    fixture
        .registry
        .revoke(&revocation, fixture.identity.public())
        .expect("revoke phone");

    let phone_error = fixture
        .registry
        .verify_device_signature(&fixture.phone.id(), b"daily traffic", &phone_signature, NOW)
        .err();
    assert!(matches!(
        phone_error,
        Some(CryptoError::DeviceRevoked { .. })
    ));
    assert!(
        fixture
            .registry
            .verify_device_signature(
                &fixture.laptop.id(),
                b"daily traffic",
                &laptop_signature,
                NOW
            )
            .is_ok(),
        "另一台设备不受影响"
    );
    assert_eq!(
        fixture.registry.status(&fixture.phone.id()),
        Some(DeviceStatus::Revoked)
    );
    assert_eq!(
        fixture.registry.status(&fixture.laptop.id()),
        Some(DeviceStatus::Authorized)
    );
    assert_eq!(fixture.registry.authorized_devices().count(), 1);
}

#[test]
fn replayed_and_out_of_order_records_are_rejected() {
    let mut fixture = Fixture::new();
    let record = DeviceAuthorization::issue_with_nonce(
        &fixture.identity,
        fixture.laptop.public().descriptor(),
        "laptop",
        fixture.sequence(),
        NOW,
        [3u8; 16],
    )
    .expect("label fits");
    fixture
        .registry
        .authorize(&record, fixture.identity.public(), NOW)
        .expect("first submission");
    let replay = fixture
        .registry
        .authorize(&record, fixture.identity.public(), NOW)
        .err();
    assert!(matches!(
        replay,
        Some(CryptoError::Replay { .. }) | Some(CryptoError::SequenceOutOfOrder { .. })
    ));
}

#[test]
fn records_from_another_identity_are_refused() {
    let fixture = Fixture::new();
    let intruder = stranger(51);
    let forged = DeviceAuthorization::issue_with_nonce(
        &intruder,
        fixture.laptop.public().descriptor(),
        "laptop",
        99,
        NOW,
        [4u8; 16],
    )
    .expect("label fits");
    let mut fresh = DeviceRegistry::new();
    let error = fresh
        .authorize(&forged, fixture.identity.public(), NOW)
        .err();
    assert!(matches!(error, Some(CryptoError::WrongIdentity)));
}

#[test]
fn an_expired_device_certificate_is_refused() {
    let fixture = Fixture::new();
    let record = DeviceAuthorization::issue_with_nonce(
        &fixture.identity,
        fixture.laptop.public().descriptor(),
        "laptop",
        50,
        NOW,
        [5u8; 16],
    )
    .expect("label fits");
    let just_inside = record.valid_until_ms();
    assert!(
        record
            .verify_at(fixture.identity.public(), just_inside)
            .is_ok()
    );
    let error = record
        .verify_at(fixture.identity.public(), just_inside + 1)
        .err();
    assert!(matches!(
        error,
        Some(CryptoError::AuthorizationExpired { .. })
    ));

    let mut registry = DeviceRegistry::new();
    registry
        .authorize(&record, fixture.identity.public(), NOW)
        .expect("still valid at issue time");
    let signature = fixture.laptop.sign_challenge(b"late");
    let error = registry
        .verify_device_signature(&fixture.laptop.id(), b"late", &signature, just_inside + 1)
        .err();
    assert!(matches!(
        error,
        Some(CryptoError::AuthorizationExpired { .. })
    ));
}

#[test]
fn tampering_with_an_authorization_record_breaks_verification() {
    let fixture = Fixture::new();
    let record = DeviceAuthorization::issue_with_nonce(
        &fixture.identity,
        fixture.phone.public().descriptor(),
        "phone",
        77,
        NOW,
        [6u8; 16],
    )
    .expect("label fits");
    let mut bytes = record.to_bytes().expect("encodes");
    bytes[40] ^= 0x01;
    let tampered = DeviceAuthorization::from_bytes(&bytes).expect("shape is still valid");
    assert!(tampered.verify(fixture.identity.public()).is_err());
}

#[test]
fn a_rejected_record_leaves_sequence_state_untouched() {
    let mut fixture = Fixture::new();
    // 序号 2 的记录针对一个未登记设备：必须失败，且不能吃掉序号 2。
    let unknown =
        meshline_crypto::DeviceKeys::from_seed(&meshline_crypto::Seed::from_bytes([61u8; 32]));
    let orphan = Revocation::issue_with_nonce(
        &fixture.identity,
        unknown.public().descriptor(),
        fixture.sequence(),
        2_000,
        [9u8; 16],
    );
    let error = fixture
        .registry
        .revoke(&orphan, fixture.identity.public())
        .err();
    assert!(matches!(error, Some(CryptoError::UnknownDevice { .. })));

    // 同一序号上的授权记录仍然可用：失败的吊销没有推进序号。
    let phone_again = DeviceAuthorization::issue_with_nonce(
        &fixture.identity,
        fixture.phone.public().descriptor(),
        "phone",
        fixture.sequence(),
        2_000,
        [10u8; 16],
    )
    .expect("label fits");
    assert!(
        fixture
            .registry
            .authorize(&phone_again, fixture.identity.public(), 2_000)
            .is_ok(),
        "被拒绝的记录不能消耗序号"
    );
}
