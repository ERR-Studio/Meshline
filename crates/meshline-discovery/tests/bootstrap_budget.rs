// SPDX-License-Identifier: GPL-3.0-or-later
//! bootstrap 版本的对称差预算与 anchor 前移（ADR-0012 第 3 节）。
//!
//! 这一组只针对「换掉多少」。基准是 `anchor` 而不是上一版：小步会累积，六次「每次只换三分之一」
//! 之后早已越界。越过预算的唯一出口是升级门槛，而那恰好也是 anchor 前移的门槛。

mod support;

use meshline_discovery::bootstrap::{
    BootstrapEntry, Chain, ESCALATED_THRESHOLD, GENESIS_THRESHOLD, OPERATOR_THRESHOLD, Publication,
    Rejection, Verdict,
};
use support::{Keys, entries, genesis_chain, peers};

const ADDED_AT: u64 = 1_700_000_000;

#[test]
fn a_version_that_drifts_past_one_third_is_rejected() {
    let keys = Keys::new();
    let (mut chain, genesis_digest) = genesis_chain(&keys, &peers(1..=12), ADDED_AT);
    // 换掉六条：对称差 12，是三倍预算。
    let next = Publication::new(
        2,
        genesis_digest,
        entries(&peers(7..=18), &support::distinct_operators, ADDED_AT),
        ADDED_AT + 60,
    )
    .expect("a version")
    .seal(&keys.signers(GENESIS_THRESHOLD))
    .expect("signed by the baseline threshold");
    match chain.offer(next, ADDED_AT + 60) {
        Err(Rejection::OverBudget { drift, anchor }) => {
            assert_eq!(drift, 12);
            assert_eq!(anchor, 12);
        }
        other => panic!("a full replacement is over budget, got {other:?}"),
    }
}

#[test]
fn the_budget_is_measured_against_the_anchor_so_small_steps_accumulate() {
    let keys = Keys::new();
    let (mut chain, genesis_digest) = genesis_chain(&keys, &peers(1..=12), ADDED_AT);

    // 第一步：换掉两条，正好用掉三分之一预算。
    let step_one = Publication::new(
        2,
        genesis_digest,
        entries(&peers(3..=14), &support::distinct_operators, ADDED_AT),
        ADDED_AT + 60,
    )
    .expect("a version")
    .seal(&keys.signers(GENESIS_THRESHOLD))
    .expect("signed");
    let step_one_digest = step_one.digest().expect("digest");
    assert!(chain.offer(step_one, ADDED_AT + 60).is_ok());

    // 第二步：再换两条。对上一版而言差别还是只有三分之一——按「上一版」算会一路合规下去。
    let step_two = Publication::new(
        3,
        step_one_digest,
        entries(&peers(5..=16), &support::distinct_operators, ADDED_AT),
        ADDED_AT + 120,
    )
    .expect("a version")
    .seal(&keys.signers(GENESIS_THRESHOLD))
    .expect("signed");
    match chain.offer(step_two, ADDED_AT + 120) {
        Err(Rejection::OverBudget { drift, anchor }) => {
            assert_eq!(
                drift, 8,
                "the cumulative drift against the anchor is eight entries"
            );
            assert_eq!(anchor, 12);
        }
        other => panic!("cumulative drift must be counted against the anchor, got {other:?}"),
    }
}

fn list(keys: &Keys, operators: &[[u8; 32]], peers: &[u8]) -> Vec<BootstrapEntry> {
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
fn an_over_budget_change_needs_six_of_seven_plus_three_operators_and_moves_the_anchor() {
    let keys = Keys::new();
    let operator_keys: Vec<meshline_discovery::Key> = (0..OPERATOR_THRESHOLD)
        .map(|_| meshline_discovery::Key::generate().expect("randomness"))
        .collect();
    let operators: Vec<[u8; 32]> = operator_keys.iter().map(|key| key.public()).collect();

    let genesis_version = Publication::new(
        1,
        [0u8; 32],
        list(&keys, &operators, &peers(1..=12)),
        ADDED_AT,
    )
    .expect("a version")
    .seal(&keys.signers(GENESIS_THRESHOLD))
    .expect("signed");
    let genesis_digest = genesis_version.digest().expect("digest");
    let mut chain = Chain::genesis(genesis_version, keys.ring.clone()).expect("genesis");

    // 越预算、但带齐 6-of-7 与 3 个运营者：这正是升级门槛。
    let mut signers: Vec<&meshline_discovery::Key> = keys.signers(ESCALATED_THRESHOLD);
    signers.extend(operator_keys.iter().take(OPERATOR_THRESHOLD));
    let replacement = Publication::new(
        2,
        genesis_digest,
        list(&keys, &operators, &peers(50..=61)),
        ADDED_AT + 60,
    )
    .expect("a version")
    .seal(&signers)
    .expect("signed");
    match chain.offer(replacement, ADDED_AT + 60) {
        Ok(Verdict::Accepted {
            anchor_advanced: true,
        }) => {}
        other => panic!("the escalated threshold is the anchor-move threshold, got {other:?}"),
    }
    assert_eq!(chain.anchor().version(), 2, "the anchor moved");

    // anchor 前移之后，下一次改动按新基准衡量。
    let replacement_digest = chain.anchor().digest().expect("digest");
    let next = Publication::new(
        3,
        replacement_digest,
        list(&keys, &operators, &peers(52..=63)),
        ADDED_AT + 120,
    )
    .expect("a version")
    .seal(&keys.signers(GENESIS_THRESHOLD))
    .expect("signed");
    assert!(
        chain.offer(next, ADDED_AT + 120).is_ok(),
        "against the new anchor this step is small again"
    );
}
