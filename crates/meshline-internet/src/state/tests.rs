// SPDX-License-Identifier: GPL-3.0-or-later
//! 共享状态的单元测试：地址分类、路径计数、打洞失败连击。

use super::*;
use crate::policy::DialPolicy;
use libp2p::identity::Keypair;

fn shared() -> (Arc<Shared>, PeerId) {
    let key = Keypair::generate_ed25519();
    let local = key.public().to_peer_id();
    let node = crate::identity::node_id_of(local).expect("ed25519");
    let (commands, _rx) = mpsc::unbounded_channel();
    (Shared::new(node, local, 1024, commands), local)
}

#[test]
fn relayed_addresses_are_classified_by_the_circuit_component() {
    let direct: Multiaddr = "/ip4/127.0.0.1/tcp/4001".parse().expect("addr");
    let relayed: Multiaddr =
        "/ip4/127.0.0.1/tcp/4001/p2p-circuit/p2p/12D3KooWDpJ7As7BWAwRMfu1VU2WCqNjvq387JEYKDBj4kx6nXTN"
            .parse()
            .expect("addr");
    assert!(!is_relayed(&direct));
    assert!(is_relayed(&relayed));
}

#[test]
fn candidates_split_by_path_and_relay_uses_are_counted_once_per_switch() {
    let (shared, peer) = shared();
    let direct: Multiaddr = "/ip4/127.0.0.1/tcp/4001".parse().expect("addr");
    let relayed: Multiaddr =
        "/ip4/127.0.0.1/tcp/4001/p2p-circuit/p2p/12D3KooWDpJ7As7BWAwRMfu1VU2WCqNjvq387JEYKDBj4kx6nXTN"
            .parse()
            .expect("addr");
    shared.learn_addrs(peer, vec![direct.clone(), relayed.clone()]);
    assert_eq!(shared.candidates(peer, Path::Direct), vec![direct]);
    assert_eq!(shared.candidates(peer, Path::Relay), vec![relayed]);
    assert!(shared.has_relay_path(peer));

    shared.set_path(peer, Path::Relay);
    shared.set_path(peer, Path::Relay);
    assert_eq!(
        shared.relay_uses(),
        1,
        "a repeated observation is not a new relay session"
    );
    shared.set_path(peer, Path::Direct);
    shared.set_path(peer, Path::Relay);
    assert_eq!(shared.relay_uses(), 2);
}

#[test]
fn the_hole_punch_streak_promotes_on_the_second_failure() {
    let (shared, peer) = shared();
    assert_eq!(shared.note_hole_punch_failure(peer), None);
    assert_eq!(
        shared.note_hole_punch_failure(peer),
        Some(Trigger::HolePunchFailures { count: 2 })
    );
    shared.note_direct(peer);
    assert_eq!(
        shared.policies_with(peer, DialPolicy::default()).failures(),
        0
    );
}
