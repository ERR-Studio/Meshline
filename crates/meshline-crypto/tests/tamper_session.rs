// SPDX-License-Identifier: GPL-3.0-or-later
//! 篡改矩阵（会话层）：会话 hello、会话报文、群钥链与 Channel 信封。
//!
//! 每个结构都逐字节（按步长取样）翻转，要求「解不开、验不过或协商失败」，不得静默接受。

mod common;

use common::{Fixture, TEST_NOW as NOW};
use meshline_crypto::session::PeerTrust;
use meshline_crypto::session::group::{ReceivingChain, SenderKey};
use meshline_crypto::{
    Channel, ChannelGrant, ChannelPost, GroupId, PrekeyBundle, SenderKeyDistribution,
    SenderKeyMessage, SessionHello, SessionMessage,
};

const STRIDE: usize = 17;

fn flip_positions(len: usize) -> Vec<usize> {
    let mut positions: Vec<usize> = (0..len).step_by(STRIDE).collect();
    for index in len.saturating_sub(8)..len {
        if !positions.contains(&index) {
            positions.push(index);
        }
    }
    positions
}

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
fn session_hello_rejects_every_flipped_byte() {
    let alice = Fixture::new();
    let bob = Fixture::with_seed(1);
    let bundle = PrekeyBundle::issue_with_nonce(bob.identity.public(), &bob.laptop, NOW, [1u8; 16]);
    let bob_contact = bob.contact("bob");
    let alice_contact = alice.contact("alice");
    let bob_trust = PeerTrust::new(&bob_contact, &bob.registry, NOW);
    let alice_trust = PeerTrust::new(&alice_contact, &alice.registry, NOW);
    let (_session, hello) = SessionHello::initiate(
        alice.identity.public(),
        &alice.phone,
        &bundle,
        &bob_trust,
        NOW,
    )
    .expect("initiate");
    let bytes = hello.to_bytes().expect("encode");
    assert_all_flips_rejected(&bytes, |candidate| {
        match SessionHello::from_bytes(candidate) {
            Ok(parsed) => parsed
                .accept(bob.identity.public(), &bob.laptop, &alice_trust)
                .is_err(),
            Err(_) => true,
        }
    });
}

#[test]
fn session_message_rejects_every_flipped_byte() {
    let alice = Fixture::new();
    let bob = Fixture::with_seed(1);
    let bundle = PrekeyBundle::issue_with_nonce(bob.identity.public(), &bob.laptop, NOW, [2u8; 16]);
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
    let message = sender.encrypt(b"payload").expect("encrypt");
    let bytes = message.to_bytes();
    assert_all_flips_rejected(&bytes, |candidate| {
        match SessionMessage::from_bytes(candidate) {
            Ok(parsed) => receiver.decrypt(&parsed).is_err(),
            Err(_) => true,
        }
    });
}

#[test]
fn sender_key_distribution_rejects_every_flipped_byte() {
    let alice = Fixture::new();
    let group = GroupId::derive(alice.identity.public(), "tamper");
    let sender = SenderKey::generate(group, 0).expect("rng");
    let distribution = sender
        .distribution(alice.identity.public(), &alice.phone, NOW)
        .expect("rng");
    let bytes = distribution.to_bytes();
    let sender_device = *alice.phone.public().descriptor();
    assert_all_flips_rejected(
        &bytes,
        |candidate| match SenderKeyDistribution::from_bytes(candidate) {
            Ok(parsed) => ReceivingChain::accept(&parsed, &sender_device, group).is_err(),
            Err(_) => true,
        },
    );
}

#[test]
fn sender_key_message_rejects_every_flipped_byte() {
    let alice = Fixture::new();
    let group = GroupId::derive(alice.identity.public(), "tamper");
    let mut sender = SenderKey::generate(group, 0).expect("rng");
    let distribution = sender
        .distribution(alice.identity.public(), &alice.phone, NOW)
        .expect("rng");
    let message = sender.seal(b"payload").expect("seal");
    let bytes = message.to_bytes();
    assert_all_flips_rejected(&bytes, |candidate| {
        let mut fresh =
            ReceivingChain::accept(&distribution, alice.phone.public().descriptor(), group)
                .expect("accept");
        match SenderKeyMessage::from_bytes(candidate) {
            Ok(parsed) => fresh.open(&parsed).is_err(),
            Err(_) => true,
        }
    });
}

#[test]
fn channel_grant_rejects_every_flipped_byte() {
    let owner = Fixture::new();
    let subscriber = Fixture::with_seed(1);
    let channel = Channel::create(owner.identity.public(), "tamper").expect("rng");
    let grant = channel
        .grant(&owner.identity, &owner.phone, subscriber.laptop.public())
        .expect("grant");
    let bytes = grant.to_bytes().expect("encode");
    assert_all_flips_rejected(&bytes, |candidate| {
        match ChannelGrant::from_bytes(candidate) {
            Ok(parsed) => parsed
                .open(&subscriber.laptop, owner.identity.public())
                .is_err(),
            Err(_) => true,
        }
    });
}

#[test]
fn channel_post_rejects_every_flipped_byte() {
    let owner = Fixture::new();
    let channel = Channel::create(owner.identity.public(), "tamper").expect("rng");
    let post = channel.post(&owner.identity, b"payload").expect("post");
    let bytes = post.to_bytes().expect("encode");
    let key = channel.key().to_bytes();
    assert_all_flips_rejected(&bytes, |candidate| {
        match ChannelPost::from_bytes(candidate) {
            Ok(parsed) => parsed
                .read(
                    owner.identity.public(),
                    &meshline_crypto::ChannelKey::from_bytes(key),
                    0,
                )
                .is_err(),
            Err(_) => true,
        }
    });
}
