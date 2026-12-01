// SPDX-License-Identifier: GPL-3.0-or-later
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

#[test]
fn operators_that_left_the_list_lose_their_authority() {
    let keys = Keys::new();
    let leaving: Vec<meshline_discovery::Key> = (0..OPERATOR_THRESHOLD)
        .map(|_| meshline_discovery::Key::generate().expect("randomness"))
        .collect();
    let staying: Vec<meshline_discovery::Key> = (0..OPERATOR_THRESHOLD)
        .map(|_| meshline_discovery::Key::generate().expect("randomness"))
        .collect();

    // 身份 1..=3 的三条条目属于即将退出的运营者，其余条目属于留在列表里的运营者。
    // 运营者绑定在条目身份上，而不是列表里的位置——否则「删掉前三条」会连带换掉别人的运营者。
    let list = |peer_ids: &[u8]| -> Vec<BootstrapEntry> {
        peer_ids
            .iter()
            .map(|peer| {
                let operator = match peer {
                    1..=3 => leaving[usize::from(*peer) - 1].public(),
                    other => staying[usize::from(*other) % staying.len()].public(),
                };
                BootstrapEntry::new(
                    [*peer; 32],
                    vec![format!("/ip4/198.51.100.{peer}/tcp/4001")],
                    ADDED_AT,
                    operator,
                )
                .expect("valid entry")
            })
            .collect()
    };

    let genesis = Publication::new(1, [0u8; 32], list(&peers(1..=24)), ADDED_AT)
        .expect("a version")
        .seal(&keys.signers(GENESIS_THRESHOLD))
        .expect("signed");
    let genesis_digest = genesis.digest().expect("digest");
    let mut chain = Chain::genesis(genesis, keys.ring.clone()).expect("genesis");

    // 普通更新：删掉那三条（对称差 3，24 条的预算是 8），4-of-7 创世签名即可，anchor 不动。
    let trimmed = Publication::new(2, genesis_digest, list(&peers(4..=24)), ADDED_AT + 60)
        .expect("a version")
        .seal(&keys.signers(GENESIS_THRESHOLD))
        .expect("signed");
    let trimmed_digest = trimmed.digest().expect("digest");
    assert!(chain.offer(trimmed, ADDED_AT + 60).is_ok());
    assert_eq!(
        chain.anchor().version(),
        1,
        "an ordinary update does not move the anchor"
    );
    let trimmed_entries = list(&peers(4..=24));

    // 已经离开列表的三位运营者不能再签：运营者集合来自**当前**版本，不是 anchor。
    let after_leaving =
        Publication::new(3, trimmed_digest, trimmed_entries.clone(), ADDED_AT + 120)
            .expect("a version")
            .seal(&leaving.iter().collect::<Vec<_>>())
            .expect("signed");
    match chain.offer(after_leaving, ADDED_AT + 120) {
        Err(meshline_discovery::bootstrap::Rejection::UnderSigned { genesis, operators }) => {
            assert_eq!(genesis, 0);
            assert_eq!(operators, 0, "operators come from the current list");
        }
        other => panic!("removed operators must not keep signing authority, got {other:?}"),
    }

    // 仍在列表里的运营者可以签。
    let by_current = Publication::new(4, trimmed_digest, trimmed_entries, ADDED_AT + 180)
        .expect("a version")
        .seal(&staying.iter().collect::<Vec<_>>())
        .expect("signed");
    match chain.offer(by_current, ADDED_AT + 180) {
        Ok(Verdict::Accepted { .. }) => {}
        other => panic!("current operators must be able to publish, got {other:?}"),
    }
}
