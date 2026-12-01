//! 会话、群钥链与 Channel 的行为测试。
//!
//! 证明的安全性质：
//! - hello 的签名覆盖封装密文，替换密文必须导致验签失败（不能把真身份配上假协商）。
//! - 双方独立算出同一会话密钥；报文按方向分开，重放与乱序都被拒绝。
//! - 换钥计数器生效：代次不一致时双方拒绝旧报文。
//! - 群钥链只能按序解开，签名分发记录不能伪造，旧纪元分发记录不能回滚接收端。
//! - Channel 只有所有者能发；分发信封只对指定设备有效。

mod common;

use common::{Fixture, stranger};
use meshline_crypto::session::group::{ReceivingChain, SenderKey};
use meshline_crypto::{Channel, ChannelPost, CryptoError, GroupId, PrekeyBundle, SessionHello};

const NOW: u64 = 1_700_000_000_000;

fn established() -> (Fixture, Fixture) {
    let alice = Fixture::new();
    let bob = Fixture::with_seed(1);
    (alice, bob)
}

#[test]
fn a_session_is_established_and_carries_both_directions() {
    let (alice, bob) = established();
    let bob_bundle = PrekeyBundle::issue(bob.identity.public(), &bob.laptop, NOW).expect("rng");
    let (mut sender, hello) =
        SessionHello::initiate(alice.identity.public(), &alice.phone, &bob_bundle, NOW)
            .expect("initiate");
    let mut receiver = hello
        .accept(bob.identity.public(), &bob.laptop)
        .expect("accept");

    let message = sender.encrypt(b"hello bob").expect("encrypt");
    assert_eq!(receiver.decrypt(&message).expect("decrypt"), b"hello bob");

    let reply = receiver.encrypt(b"hello alice").expect("encrypt");
    assert_eq!(sender.decrypt(&reply).expect("decrypt"), b"hello alice");
    assert_eq!(sender.role(), meshline_crypto::session::Role::Initiator);
}

#[test]
fn a_hello_with_swapped_ciphertext_is_rejected() {
    let (alice, bob) = established();
    let bob_bundle = PrekeyBundle::issue(bob.identity.public(), &bob.laptop, NOW).expect("rng");
    let (_sender, hello) =
        SessionHello::initiate(alice.identity.public(), &alice.phone, &bob_bundle, NOW)
            .expect("initiate");
    let mut bytes = hello.to_bytes().expect("encode");
    let last = bytes.len() - 70;
    bytes[last] ^= 0x40;
    let tampered = SessionHello::from_bytes(&bytes).expect("shape survives");
    assert!(matches!(
        tampered.accept(bob.identity.public(), &bob.laptop),
        Err(CryptoError::InvalidSignature)
    ));
}

#[test]
fn replayed_and_out_of_order_messages_are_refused() {
    let (alice, bob) = established();
    let bob_bundle = PrekeyBundle::issue(bob.identity.public(), &bob.laptop, NOW).expect("rng");
    let (mut sender, hello) =
        SessionHello::initiate(alice.identity.public(), &alice.phone, &bob_bundle, NOW)
            .expect("initiate");
    let mut receiver = hello
        .accept(bob.identity.public(), &bob.laptop)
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
    let (alice, bob) = established();
    let bob_bundle = PrekeyBundle::issue(bob.identity.public(), &bob.laptop, NOW).expect("rng");
    let (mut sender, hello) =
        SessionHello::initiate(alice.identity.public(), &alice.phone, &bob_bundle, NOW)
            .expect("initiate");
    let mut receiver = hello
        .accept(bob.identity.public(), &bob.laptop)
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

    let intruder_device = Fixture::with_seed(3);
    let error = distribution
        .verify(intruder_device.phone.public().descriptor())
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
fn an_old_epoch_distribution_cannot_roll_the_receiver_back() {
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
    assert_eq!(rotated.epoch(), 1);

    let mut receiver =
        ReceivingChain::accept(&rotated, alice.phone.public().descriptor(), group).expect("accept");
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
        .post(&owner.identity, 1, b"release notes")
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
fn a_tampered_channel_post_does_not_decrypt() {
    let owner = Fixture::new();
    let channel = Channel::create(owner.identity.public(), "news").expect("rng");
    let post = channel.post(&owner.identity, 1, b"body").expect("post");
    let mut bytes = post.to_bytes().expect("encode");
    let target = bytes.len() - 20;
    bytes[target] ^= 0x01;
    let tampered = ChannelPost::from_bytes(&bytes).expect("shape survives");
    assert!(
        tampered
            .read(owner.identity.public(), channel.key(), 0)
            .is_err()
    );
}
