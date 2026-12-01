//! 第二条签发权：当前列表里的运营者（ADR-0012 第 3 节）。
//!
//! 创世密钥环可以逐渐退役：当列表里的运营者足够分散时，他们自己就能发布下一版。门槛是 `≥3`
//! 个**不同**运营者，签名者按运营者身份去重。

mod support;

use meshline_discovery::bootstrap::{
    BootstrapEntry, Chain, GENESIS_THRESHOLD, OPERATOR_THRESHOLD, Publication, Verdict,
};
use support::{Keys, peers};

const ADDED_AT: u64 = 1_700_000_000;

/// 三个运营者的钥匙与创世钥匙无关：他们是当前列表里的条目运营者。
fn operator_set() -> (Vec<meshline_discovery::Key>, Vec<[u8; 32]>) {
    let keys: Vec<meshline_discovery::Key> = (0..OPERATOR_THRESHOLD)
        .map(|_| meshline_discovery::Key::generate().expect("randomness"))
        .collect();
    let publics = keys.iter().map(|key| key.public()).collect();
    (keys, publics)
}

fn list_with_operators(keys: &Keys, operators: &[[u8; 32]], peers: &[u8]) -> Vec<BootstrapEntry> {
    peers
        .iter()
        .enumerate()
        .map(|(index, peer)| {
            let operator = operators
                .get(index)
                .copied()
                .unwrap_or_else(|| keys.keys[index % keys.keys.len()].public());
            BootstrapEntry::new(
                [*peer; 32],
                vec![format!("/ip4/198.51.100.{peer}/tcp/4001")],
                ADDED_AT,
                operator,
            )
            .expect("valid entry")
        })
        .collect()
}

#[test]
fn three_distinct_operators_can_publish_without_the_genesis_keyring() {
    let keys = Keys::new();
    let (operator_keys, operators) = operator_set();
    let genesis_version = Publication::new(
        1,
        [0u8; 32],
        list_with_operators(&keys, &operators, &peers(1..=12)),
        ADDED_AT,
    )
    .expect("a version")
    .seal(&keys.signers(GENESIS_THRESHOLD))
    .expect("signed");
    let genesis_digest = genesis_version.digest().expect("digest");
    let mut chain = Chain::genesis(genesis_version, keys.ring.clone()).expect("genesis");

    // 一把创世钥匙都没用：三个运营者自己就能发下一版。
    let next = Publication::new(
        2,
        genesis_digest,
        list_with_operators(&keys, &operators, &peers(3..=14)),
        ADDED_AT + 60,
    )
    .expect("a version")
    .seal(&operator_keys.iter().collect::<Vec<_>>())
    .expect("signed by three operators");
    match chain.offer(next, ADDED_AT + 60) {
        Ok(Verdict::Accepted {
            anchor_advanced: false,
        }) => {}
        other => panic!("three distinct operators must be able to publish, got {other:?}"),
    }
}
