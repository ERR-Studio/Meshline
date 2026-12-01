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
fn an_equal_version_never_replaces_a_newer_one() {
    let keys = Keys::new();
    let (mut chain, genesis_digest) = genesis_chain(&keys, &peers(1..=12), ADDED_AT);
    let newer = Publication::new(
        2,
        genesis_digest,
        entries(&peers(3..=14), &support::distinct_operators, ADDED_AT),
        ADDED_AT + 60,
    )
    .expect("a version")
    .seal(&keys.signers(GENESIS_THRESHOLD))
    .expect("signed");
    assert!(chain.offer(newer, ADDED_AT + 60).is_ok());

    let stale = Publication::new(
        2,
        genesis_digest,
        entries(&peers(4..=15), &support::distinct_operators, ADDED_AT),
        ADDED_AT + 90,
    )
    .expect("a version")
    .seal(&keys.signers(GENESIS_THRESHOLD))
    .expect("signed");
    assert!(
        matches!(
            chain.offer(stale, ADDED_AT + 90),
            Err(Rejection::Stale {
                known: 2,
                offered: 2
            }) | Ok(Verdict::Ignored { .. })
        ),
        "an equal version may be ignored, never accepted as a new one"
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
