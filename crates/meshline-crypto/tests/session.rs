// SPDX-License-Identifier: GPL-3.0-or-later
//! 会话、群钥链与 Channel 的行为测试。
//!
//! 证明的安全性质：
//! - 会话只能在「联系人清单 + 设备登记簿 + 有效期」三者都通过时建立（C-DEV-1）。
//! - hello 的签名覆盖封装密文，替换密文必须导致验签失败。
//! - 报文按方向分开，重放与乱序都被拒绝；换钥计数器生效。
//! - 群钥链只能按序解开，分发记录不能伪造，也不能用同一纪元的旧记录回滚接收端。
//! - Channel 只有所有者能发；分发信封只对指定设备有效。

mod common;

use common::{Fixture, TEST_NOW as NOW, stranger};
use meshline_crypto::session::PeerTrust;
use meshline_crypto::session::group::{ReceivingChain, SenderKey};
use meshline_crypto::{
    Channel, CryptoError, DeviceAuthorization, DeviceKeys, DeviceRegistry, GroupId, Identity,
    PrekeyBundle, Revocation, Seed, SessionHello,
};

fn pair() -> (Fixture, Fixture) {
    (Fixture::new(), Fixture::with_seed(1))
}

/// 两端各自的信任视图（联系人邀请 + 对端登记簿）。
fn session_pair() -> (Fixture, Fixture, PrekeyBundle) {
    let (alice, bob) = pair();
    let bundle = PrekeyBundle::issue_with_nonce(bob.identity.public(), &bob.laptop, NOW, [7u8; 16]);
    (alice, bob, bundle)
}

#[test]
fn a_session_is_established_and_carries_both_directions() {
    let (alice, bob, bundle) = session_pair();
    let bob_contact = bob.contact("bob");
    let alice_contact = alice.contact("alice");
    let bob_trust = PeerTrust::new(&bob_contact, &bob.registry, NOW);
    let alice_trust = PeerTrust::new(&alice_contact, &alice.registry, NOW);
    let (mut sender, hello) = SessionHello::initiate(
        alice.identity.public(),
        &alice.phone,
        &bundle,
        &bob_trust,
        NOW,
    )
    .expect("initiate");
    let mut receiver = hello
        .accept(bob.identity.public(), &bob.laptop, &alice_trust)
        .expect("accept");

    let message = sender.encrypt(b"hello bob").expect("encrypt");
    assert_eq!(receiver.decrypt(&message).expect("decrypt"), b"hello bob");
    let reply = receiver.encrypt(b"hello alice").expect("encrypt");
    assert_eq!(sender.decrypt(&reply).expect("decrypt"), b"hello alice");
    assert_eq!(sender.role(), meshline_crypto::session::Role::Initiator);
}

#[test]
fn a_device_claiming_an_identity_without_authorization_cannot_open_a_session() {
    let (alice, bob) = pair();
    let attacker_device = DeviceKeys::from_seed(&Seed::from_bytes([77u8; 32]));
    // 攻击者拿 Alice 的公开身份 + 自己的设备钥匙签一份 hello。
    let bundle = PrekeyBundle::issue_with_nonce(bob.identity.public(), &bob.laptop, NOW, [8u8; 16]);
    let bob_contact = bob.contact("bob");
    let attacker_trust = PeerTrust::new(&bob_contact, &bob.registry, NOW);
    let (_, hello) = SessionHello::initiate(
        alice.identity.public(),
        &attacker_device,
        &bundle,
        &attacker_trust,
        NOW,
    )
    .expect("attacker can build a hello");

    // Bob 侧：Alice 的联系人清单里没有这台设备 → 拒绝。
    let alice_contact = alice.contact("alice");
    let alice_trust = PeerTrust::new(&alice_contact, &alice.registry, NOW);
    let error = hello
        .accept(bob.identity.public(), &bob.laptop, &alice_trust)
        .err();
    assert!(matches!(error, Some(CryptoError::IdentityMismatch { .. })));
}

#[test]
fn a_revoked_or_expired_peer_device_cannot_open_a_session() {
    let (alice, bob) = pair();
    let bob_contact = bob.contact("bob");
    let bundle = PrekeyBundle::issue_with_nonce(bob.identity.public(), &bob.laptop, NOW, [9u8; 16]);
    let bob_trust = PeerTrust::new(&bob_contact, &bob.registry, NOW);
    let (_, hello) = SessionHello::initiate(
        alice.identity.public(),
        &alice.phone,
        &bundle,
        &bob_trust,
        NOW,
    )
    .expect("initiate");
    let alice_contact = alice.contact("alice");

    // 吊销 Alice 的手机之后，Bob 用同一份清单 + 更新后的登记簿建立会话必须失败。
    let mut revoked = alice.registry.clone();
    let revocation = Revocation::issue_with_nonce(
        &alice.identity,
        alice.phone.public().descriptor(),
        alice.sequence(),
        NOW,
        [11u8; 16],
    );
    revoked
        .revoke(&revocation, alice.identity.public())
        .expect("revoke phone");
    let trust = PeerTrust::new(&alice_contact, &revoked, NOW);
    let error = hello
        .accept(bob.identity.public(), &bob.laptop, &trust)
        .err();
    assert!(matches!(error, Some(CryptoError::DeviceRevoked { .. })));

    // 有效期过后同样拒绝。
    let late = NOW + meshline_crypto::device::validity::AUTHORIZATION_VALIDITY_MS + 1;
    let stale_trust = PeerTrust::new(&alice_contact, &alice.registry, late);
    let error = hello
        .accept(bob.identity.public(), &bob.laptop, &stale_trust)
        .err();
    assert!(matches!(
        error,
        Some(CryptoError::AuthorizationExpired { .. })
    ));
}

#[test]
fn a_hello_with_swapped_ciphertext_is_rejected() {
    let (alice, bob, bundle) = session_pair();
    let bob_contact = bob.contact("bob");
    let alice_contact = alice.contact("alice");
    let bob_trust = PeerTrust::new(&bob_contact, &bob.registry, NOW);
    let alice_trust = PeerTrust::new(&alice_contact, &alice.registry, NOW);
    let (_, hello) = SessionHello::initiate(
        alice.identity.public(),
        &alice.phone,
        &bundle,
        &bob_trust,
        NOW,
    )
    .expect("initiate");
    let mut bytes = hello.to_bytes().expect("encode");
    let last = bytes.len() - 70;
    bytes[last] ^= 0x40;
    let tampered = SessionHello::from_bytes(&bytes).expect("shape survives");
    let error = tampered
        .accept(bob.identity.public(), &bob.laptop, &alice_trust)
        .expect_err("tampered hello must be rejected");
    assert!(
        matches!(
            error,
            CryptoError::InvalidSignature | CryptoError::AgreementFailed
        ),
        "unexpected error: {error:?}"
    );
}

#[test]
fn replayed_and_out_of_order_messages_are_refused() {
    let (alice, bob, bundle) = session_pair();
    let bob_contact = bob.contact("bob");
    let alice_contact = alice.contact("alice");
    let bob_trust = PeerTrust::new(&bob_contact, &bob.registry, NOW);
    let alice_trust = PeerTrust::new(&alice_contact, &alice.registry, NOW);
    let (mut sender, hello) = SessionHello::initiate(
        alice.identity.public(),
        &alice.phone,
        &bundle,
        &bob_trust,
        NOW,
    )
    .expect("initiate");
    let mut receiver = hello
        .accept(bob.identity.public(), &bob.laptop, &alice_trust)
        .expect("accept");

    let first = sender.encrypt(b"one").expect("encrypt");
    let second = sender.encrypt(b"two").expect("encrypt");
    assert_eq!(receiver.decrypt(&first).expect("first"), b"one");
    assert!(matches!(
        receiver.decrypt(&first),
        Err(CryptoError::CounterOutOfOrder { .. })
    ));
    assert_eq!(receiver.decrypt(&second).expect("second"), b"two");
}

#[test]
fn rekeying_moves_both_sides_to_a_new_generation() {
    let (alice, bob, bundle) = session_pair();
    let bob_contact = bob.contact("bob");
    let alice_contact = alice.contact("alice");
    let bob_trust = PeerTrust::new(&bob_contact, &bob.registry, NOW);
    let alice_trust = PeerTrust::new(&alice_contact, &alice.registry, NOW);
    let (mut sender, hello) = SessionHello::initiate(
        alice.identity.public(),
        &alice.phone,
        &bundle,
        &bob_trust,
        NOW,
    )
    .expect("initiate");
    let mut receiver = hello
        .accept(bob.identity.public(), &bob.laptop, &alice_trust)
        .expect("accept");

    let old = sender.encrypt(b"before").expect("encrypt");
    sender.rekey().expect("rekey");
    receiver.rekey().expect("rekey");
    let fresh = sender.encrypt(b"after").expect("encrypt");
    assert_eq!(sender.generation(), 1);
    assert_eq!(receiver.decrypt(&fresh).expect("decrypt"), b"after");
    assert!(matches!(
        receiver.decrypt(&old),
        Err(CryptoError::GenerationMismatch { .. })
    ));
}

#[test]
fn sender_key_chain_delivers_in_order_and_resists_forgery() {
    let alice = Fixture::new();
    let group = GroupId::derive(alice.identity.public(), "research");
    let mut sender = SenderKey::generate(group, 0).expect("rng");
    let distribution = sender
        .distribution(alice.identity.public(), &alice.phone, NOW)
        .expect("rng");

    let intruder = Fixture::with_seed(3);
    let error = distribution
        .verify(intruder.phone.public().descriptor())
        .err();
    assert!(matches!(error, Some(CryptoError::IdentityMismatch { .. })));

    let mut receiver =
        ReceivingChain::accept(&distribution, alice.phone.public().descriptor(), group)
            .expect("accept distribution");
    let first = sender.seal(b"one").expect("seal");
    let second = sender.seal(b"two").expect("seal");
    assert!(matches!(
        receiver.open(&second),
        Err(CryptoError::CounterOutOfOrder { .. })
    ));
    assert_eq!(receiver.open(&first).expect("open"), b"one");
    assert_eq!(receiver.open(&second).expect("open"), b"two");
}

#[test]
fn replaying_a_consumed_epoch_distribution_cannot_reopen_messages() {
    let alice = Fixture::new();
    let group = GroupId::derive(alice.identity.public(), "ops");
    let mut sender = SenderKey::generate(group, 0).expect("rng");
    let genesis = sender
        .distribution(alice.identity.public(), &alice.phone, NOW)
        .expect("rng");
    sender.advance_epoch().expect("advance");
    let rotated = sender
        .distribution(alice.identity.public(), &alice.phone, NOW)
        .expect("rng");

    let mut receiver = ReceivingChain::accept(&rotated, alice.phone.public().descriptor(), group)
        .expect("accept rotated");
    // 同一纪元的旧记录重放：会被 `accept_next` 挡下（纪元必须严格推进）。
    let error = receiver
        .accept_next(&rotated, alice.phone.public().descriptor(), group)
        .err();
    assert!(matches!(error, Some(CryptoError::StaleDistribution { .. })));
    let error = receiver
        .accept_next(&genesis, alice.phone.public().descriptor(), group)
        .err();
    assert!(matches!(error, Some(CryptoError::StaleDistribution { .. })));
}

#[test]
fn a_channel_grant_reaches_only_the_addressed_device() {
    let owner = Fixture::new();
    let subscriber = Fixture::with_seed(1);
    let bystander = Fixture::with_seed(2);
    let channel = Channel::create(owner.identity.public(), "announcements").expect("rng");

    let grant = channel
        .grant(&owner.identity, &owner.phone, subscriber.laptop.public())
        .expect("grant");
    let key = grant
        .open(&subscriber.laptop, owner.identity.public())
        .expect("subscriber opens");
    assert_eq!(key.to_bytes(), channel.key().to_bytes());

    let wrong_device = grant.open(&bystander.laptop, owner.identity.public()).err();
    assert!(matches!(
        wrong_device,
        Some(CryptoError::IdentityMismatch { .. })
    ));

    let post = channel
        .post(&owner.identity, b"release notes")
        .expect("post");
    assert_eq!(
        post.read(owner.identity.public(), &key, 0).expect("read"),
        b"release notes"
    );
    let impostor = stranger(72);
    assert!(matches!(
        post.verify(impostor.public()),
        Err(CryptoError::WrongIdentity)
    ));
}

#[test]
fn a_registry_never_accepts_an_unlisted_device_even_with_a_valid_signature() {
    let fixture = Fixture::new();
    let outsider = DeviceKeys::from_seed(&Seed::from_bytes([91u8; 32]));
    let record = DeviceAuthorization::issue_with_nonce(
        &fixture.identity,
        outsider.public().descriptor(),
        "outsider",
        90,
        NOW,
        [12u8; 16],
    )
    .expect("label fits");
    // 记录本身是主密钥签的、也有效，但登记簿里没有它。
    let registry = DeviceRegistry::new();
    let signature = outsider.sign_challenge(b"traffic");
    let error = registry
        .verify_device_signature(&outsider.id(), b"traffic", &signature, NOW)
        .err();
    assert!(matches!(error, Some(CryptoError::UnknownDevice { .. })));
    assert!(record.verify(fixture.identity.public()).is_ok());
}

#[test]
fn identity_helper_is_stable() {
    let a: Identity = Fixture::new().identity;
    let b: Identity = Fixture::new().identity;
    assert_eq!(a.id(), b.id());
}
