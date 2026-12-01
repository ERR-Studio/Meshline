// SPDX-License-Identifier: GPL-3.0-or-later
//! bootstrap 版本链的签发权规则（ADR-0012 第 3 节）。
//!
//! 这一组只针对签名门槛：`4-of-7` 常规、`6-of-7` + 3 运营者升级、以及「同一把钥匙签两次只算一次」。
//! 额度（对称差预算与 anchor 基准）在 `bootstrap_budget.rs`。

mod support;

use meshline_discovery::bootstrap::{
    GENESIS_THRESHOLD, GenesisKeyring, Publication, Rejection, Verdict,
};
use support::{Keys, entries, genesis_chain, peers};

const ADDED_AT: u64 = 1_700_000_000;

#[test]
fn a_four_of_seven_version_inside_the_budget_is_accepted() {
    let keys = Keys::new();
    let (mut chain, genesis_digest) = genesis_chain(&keys, &peers(1..=12), ADDED_AT);
    let next = Publication::new(
        2,
        genesis_digest,
        entries(&peers(3..=14), &support::distinct_operators, ADDED_AT),
        ADDED_AT + 60,
    )
    .expect("a version")
    .seal(&keys.signers(GENESIS_THRESHOLD))
    .expect("signed");
    match chain.offer(next, ADDED_AT + 60) {
        Ok(Verdict::Accepted {
            anchor_advanced: false,
        }) => {}
        other => panic!("4-of-7 inside the budget must be accepted, got {other:?}"),
    }
    assert_eq!(
        chain.anchor().version(),
        1,
        "4-of-7 does not move the anchor"
    );
}

#[test]
fn an_under_signed_version_is_rejected() {
    let keys = Keys::new();
    let (mut chain, genesis_digest) = genesis_chain(&keys, &peers(1..=12), ADDED_AT);
    let next = Publication::new(
        2,
        genesis_digest,
        entries(&peers(2..=13), &support::distinct_operators, ADDED_AT),
        ADDED_AT + 60,
    )
    .expect("a version")
    .seal(&keys.signers(GENESIS_THRESHOLD - 1))
    .expect("signed by three keys");
    match chain.offer(next, ADDED_AT + 60) {
        Err(Rejection::UnderSigned { genesis, .. }) => assert_eq!(genesis, 3),
        other => panic!("three of seven must not publish a version, got {other:?}"),
    }
}

#[test]
fn the_same_key_signing_twice_still_counts_once() {
    let keys = Keys::new();
    let (mut chain, genesis_digest) = genesis_chain(&keys, &peers(1..=12), ADDED_AT);
    let first = keys.signers(3);
    let duplicated = vec![first[0], first[1], first[2], first[2]];
    let next = Publication::new(
        2,
        genesis_digest,
        entries(&peers(2..=13), &support::distinct_operators, ADDED_AT),
        ADDED_AT + 60,
    )
    .expect("a version")
    .seal(&duplicated)
    .expect("signed");
    assert_eq!(next.signatures().len(), 3, "sealing deduplicates by key");
    assert!(matches!(
        chain.offer(next, ADDED_AT + 60),
        Err(Rejection::UnderSigned { genesis: 3, .. })
    ));
}

#[test]
fn a_version_that_skips_known_history_is_rejected() {
    let keys = Keys::new();
    let (mut chain, _genesis_digest) = genesis_chain(&keys, &peers(1..=12), ADDED_AT);
    // prev_hash 指向一个本端从未见过的版本。
    let next = Publication::new(
        5,
        [0xab; 32],
        entries(&peers(3..=14), &support::distinct_operators, ADDED_AT),
        ADDED_AT + 60,
    )
    .expect("a version")
    .seal(&keys.signers(GENESIS_THRESHOLD))
    .expect("signed");
    assert!(matches!(
        chain.offer(next, ADDED_AT + 60),
        Err(Rejection::UnknownPredecessor)
    ));
}

#[test]
fn an_equal_version_never_replaces_the_accepted_one() {
    let keys = Keys::new();
    let (mut chain, genesis_digest) = genesis_chain(&keys, &peers(1..=12), ADDED_AT);
    let accepted = Publication::new(
        2,
        genesis_digest,
        entries(&peers(3..=14), &support::distinct_operators, ADDED_AT),
        ADDED_AT + 60,
    )
    .expect("a version")
    .seal(&keys.signers(GENESIS_THRESHOLD))
    .expect("signed");
    assert!(chain.offer(accepted.clone(), ADDED_AT + 60).is_ok());

    // 同一份内容再来一次：已知，忽略。
    assert!(matches!(
        chain.offer(accepted, ADDED_AT + 60),
        Ok(Verdict::Ignored { .. })
    ));

    // 同号、不同内容（对称差 2，仍在预算内）、签名数不多：忽略，链不变。
    let rival = Publication::new(
        2,
        genesis_digest,
        entries(&peers(2..=13), &support::distinct_operators, ADDED_AT),
        ADDED_AT + 90,
    )
    .expect("a version")
    .seal(&keys.signers(GENESIS_THRESHOLD))
    .expect("signed");
    assert!(matches!(
        chain.offer(rival, ADDED_AT + 90),
        Ok(Verdict::Ignored { .. })
    ));
    assert_eq!(chain.latest().entries().len(), 12, "the chain did not move");
}

#[test]
fn an_equal_version_does_not_get_a_cheaper_path_around_the_budget() {
    // 同号替换同样能换掉整张列表，所以它必须过与升版本一样的检查：版本链、预算、门槛。
    let keys = Keys::new();
    let (mut chain, genesis_digest) = genesis_chain(&keys, &peers(1..=12), ADDED_AT);
    let accepted = Publication::new(
        2,
        genesis_digest,
        entries(&peers(3..=14), &support::distinct_operators, ADDED_AT),
        ADDED_AT + 60,
    )
    .expect("a version")
    .seal(&keys.signers(GENESIS_THRESHOLD))
    .expect("signed");
    let accepted_digest = accepted.digest().expect("digest");
    assert!(chain.offer(accepted, ADDED_AT + 60).is_ok());

    // 同号、整张换掉、签名更多（五把）：按「只数签名」的写法会被接受。
    let replacement = Publication::new(
        2,
        accepted_digest,
        entries(&peers(60..=71), &support::distinct_operators, ADDED_AT),
        ADDED_AT + 90,
    )
    .expect("a version")
    .seal(&keys.signers(GENESIS_THRESHOLD + 1))
    .expect("signed by five keys");
    assert!(
        matches!(
            chain.offer(replacement, ADDED_AT + 90),
            Err(Rejection::OverBudget { .. })
        ),
        "an equal version must not launder a full replacement with one extra signature"
    );
    assert_eq!(chain.latest().version(), 2);
    assert_eq!(
        chain.latest().entries().len(),
        12,
        "the accepted version is untouched"
    );
}

#[test]
fn a_keyring_must_hold_exactly_seven_distinct_keys() {
    let keys = Keys::new();
    assert!(
        GenesisKeyring::new(keys.keys.iter().take(6).map(|key| key.public()).collect()).is_err()
    );
    let mut duplicated: Vec<[u8; 32]> = keys.keys.iter().map(|key| key.public()).collect();
    duplicated[6] = duplicated[0];
    assert!(GenesisKeyring::new(duplicated).is_err());
}
