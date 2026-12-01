// SPDX-License-Identifier: GPL-3.0-or-later
//! The contribution pool's distribution: who is eligible, how the pot is weighted, what is capped.

use frame_support::{assert_ok, traits::fungible::Mutate};
use meshline_chain_primitives::{EmissionConfig, NANO_PER_COIN};

use crate::{mock::*, types::DatasetCommitment, Emission, EmissionCarry, Emitted, Pallet};

const COIN: u128 = NANO_PER_COIN;
/// One verified GiB: 262,144 four-KiB chunks.
const GIB_CHUNKS: u32 = 262_144;

/// Fund the reward pool and give the curve a one-epoch tier, so a test is about distribution rather
/// than about where it sits in the four-year table.
fn pot(funded: u128) {
    assert_ok!(<Balances as Mutate<u64>>::mint_into(
        &RewardPool::get(),
        funded
    ));
    let mut cfg = EmissionConfig::ratified();
    // The curve pays exactly what the pool holds in one epoch, so the test sees the whole pot.
    cfg.pool = funded;
    // One long tier and a denominator of one: every epoch in a test pays the whole pool, so the
    // assertions are about distribution rather than about the halving table.
    cfg.tier_epochs = 1_000;
    cfg.tier_denominator = 1;
    Emission::<Test>::put(cfg);
}

fn balance_of(who: u64) -> u128 {
    crate::mock::Balances::free_balance(who)
}

/// A committed dataset of exactly `gib` GiB, which is what the chain counts as verified storage.
fn commit_gib(who: u64, gib: u32) {
    crate::Datasets::<Test>::insert(
        who,
        DatasetCommitment {
            set_root: [1u8; 32],
            shards: gib,
            chunks: GIB_CHUNKS,
            epoch: 1,
        },
    );
}

/// An operator that passes every eligibility rule with `gib` GiB of verified storage.
fn eligible(who: u64, gib: u32) {
    assert_ok!(crate::Pallet::<Test>::add_storage_bond(&who, gib));
    commit_gib(who, gib);
    crate::InServiceAt::<Test>::insert(who, Pallet::<Test>::now_secs());
    advance(30 * 86_400);
}

#[test]
fn an_epoch_pays_the_validator_slice_and_then_the_operators() {
    new_test_ext(&[1, 2]).execute_with(|| {
        pot(1_000_000 * COIN);
        eligible(1, 100);
        eligible(2, 100);
        let (one, two) = (balance_of(1), balance_of(2));
        let _ = crate::Pallet::<Test>::distribute_emission(0, 1);
        // 15% of the pool balance goes to the validator slice.
        assert_eq!(balance_of(7_780), 150_000 * COIN);
        // The operator pot is 85%; each of two operators is capped by the 2% pot ceiling and, below
        // it, by what its own bond may earn in an epoch.
        let pot = 850_000 * COIN;
        let ceiling = (pot * 200 / 10_000).min(100 * COIN / 2);
        assert_eq!(balance_of(1) - one, ceiling);
        assert_eq!(balance_of(2) - two, ceiling);
        assert_eq!(Emitted::<Test>::get(), 150_000 * COIN + 2 * ceiling);
        // The ceiling's remainder is carried for a later epoch, not destroyed.
        let (carried, since) = EmissionCarry::<Test>::get();
        assert_eq!(carried, pot - 2 * ceiling);
        assert_eq!(
            since, 0,
            "the carry is stamped with the epoch it first appeared in"
        );
    });
}

#[test]
fn a_declared_bond_over_an_empty_dataset_earns_nothing() {
    new_test_ext(&[1]).execute_with(|| {
        pot(1_000_000 * COIN);
        // A 100 GiB bond with no dataset behind it: capacity is what was verified, not what was
        // declared.
        assert_ok!(crate::Pallet::<Test>::add_storage_bond(&1, 100));
        crate::InServiceAt::<Test>::insert(1, Pallet::<Test>::now_secs());
        advance(30 * 86_400);
        let before = balance_of(1);
        let _ = crate::Pallet::<Test>::distribute_emission(0, 1);
        assert_eq!(balance_of(1), before);
    });
}

#[test]
fn a_verified_relay_batch_is_capacity_without_storage() {
    new_test_ext(&[1]).execute_with(|| {
        pot(1_000_000 * COIN);
        // Ten bonded circuit slots and one settled batch: no dataset, no proof, still verified work.
        assert_ok!(crate::Pallet::<Test>::add_relay_bond(&1, 10));
        crate::InServiceAt::<Test>::insert(1, Pallet::<Test>::now_secs());
        // One GiB actually forwarded: bytes settled, not a batch count.
        crate::RelayBytes::<Test>::insert((1, 1), 1u64 << 30);
        advance(30 * 86_400);
        let before = balance_of(1);
        let _ = crate::Pallet::<Test>::distribute_emission(0, 1);
        assert!(
            balance_of(1) > before,
            "the independent relay role can earn"
        );
    });
}

#[test]
fn the_median_clamp_bounds_a_whales_weight() {
    // Unit-level, because end to end the 2% ceiling hides the clamp: with a realistic pot any single
    // operator is capped before the clustering rule can be seen.
    let cfg = EmissionConfig::ratified();
    let weights = Pallet::<Test>::clamped_weights(&[100, 100, 100, 1_000], &cfg);
    assert_eq!(weights, alloc::vec![100, 100, 100, 400]);
    assert_eq!(
        Pallet::<Test>::clamped_weights(&[1_000], &cfg),
        alloc::vec![1_000]
    );
}

#[test]
fn carry_is_never_split_with_the_validators() {
    new_test_ext(&[1]).execute_with(|| {
        pot(1_000_000 * COIN);
        // Nobody eligible: the whole operator pot becomes carry.
        let _ = crate::Pallet::<Test>::distribute_emission(0, 1);
        let (carried, _) = EmissionCarry::<Test>::get();
        assert_eq!(carried, 850_000 * COIN);
        let validator_before = balance_of(7_780);
        let _ = crate::Pallet::<Test>::distribute_emission(1, 2);
        // The second epoch's validator slice is 15% of *fresh* emission only: routing the carried
        // operator money through the split would pay validators twice for it.
        assert_eq!(
            balance_of(7_780) - validator_before,
            150_000 * COIN,
            "only fresh emission pays the validator slice"
        );
        let (carried_again, since) = EmissionCarry::<Test>::get();
        assert!(
            carried_again > 0,
            "the pot is still owed; the pool is what caps it"
        );
        assert_eq!(since, 0, "the age is preserved, not renewed");
    });
}

#[test]
fn an_aged_carry_is_folded_into_the_next_pot() {
    new_test_ext(&[1]).execute_with(|| {
        pot(1_000_000 * COIN);
        // Fund well above what the curve pays, so the assertion is about folding rather than about
        // the pool balance capping the pot.
        assert_ok!(<Balances as Mutate<u64>>::mint_into(
            &RewardPool::get(),
            8_000_000 * COIN
        ));
        let _ = crate::Pallet::<Test>::distribute_emission(0, 1);
        let (first, since) = EmissionCarry::<Test>::get();
        assert_eq!(first, 850_000 * COIN);
        assert_eq!(since, 0);
        // Past the carry window the tranche stops being carried, is recorded as folded, and is paid
        // into this epoch's operator pot in the same call — ADR-0003 §2's "fold into the later tiers".
        let cfg = Emission::<Test>::get();
        let _ = crate::Pallet::<Test>::distribute_emission(cfg.max_carry_epochs, 2);
        let (carried, since) = EmissionCarry::<Test>::get();
        assert!(
            carried > first,
            "the folded tranche is added to the fresh pot, not dropped"
        );
        assert_eq!(
            since, cfg.max_carry_epochs,
            "a fresh tranche starts its own clock"
        );
        assert_eq!(
            crate::FoldedRemainder::<Test>::get(),
            0,
            "the fold is paid in the pot, not left on the shelf"
        );
    });
}

#[test]
fn a_sub_gib_dataset_earns_no_storage_weight() {
    new_test_ext(&[1]).execute_with(|| {
        pot(1_000_000 * COIN);
        // A 100 Coin bond can back 100 GiB, but a one-chunk dataset is 4 KiB and counts as nothing:
        // rounding up would hand it a full GiB of weight for storing almost nothing.
        assert_ok!(crate::Pallet::<Test>::add_storage_bond(&1, 100));
        crate::Datasets::<Test>::insert(
            1,
            DatasetCommitment {
                set_root: [1u8; 32],
                shards: 1,
                chunks: 1,
                epoch: 1,
            },
        );
        crate::InServiceAt::<Test>::insert(1, Pallet::<Test>::now_secs());
        advance(30 * 86_400);
        let before = balance_of(1);
        let _ = crate::Pallet::<Test>::distribute_emission(0, 1);
        assert_eq!(balance_of(1), before);
    });
}

#[test]
fn an_under_bonded_operator_earns_nothing() {
    new_test_ext(&[1]).execute_with(|| {
        pot(1_000_000 * COIN);
        // 10 GiB is a 10 Coin bond, below the 100 Coin floor.
        eligible(1, 10);
        let before = balance_of(1);
        let _ = crate::Pallet::<Test>::distribute_emission(0, 1);
        assert_eq!(balance_of(1), before);
    });
}

#[test]
fn an_operator_inside_its_service_window_earns_nothing() {
    new_test_ext(&[1]).execute_with(|| {
        pot(1_000_000 * COIN);
        assert_ok!(crate::Pallet::<Test>::add_storage_bond(&1, 100));
        commit_gib(1, 100);
        crate::InServiceAt::<Test>::insert(1, Pallet::<Test>::now_secs());
        // Only 29 days: one short of the ratified 30.
        advance(29 * 86_400);
        let before = balance_of(1);
        let _ = crate::Pallet::<Test>::distribute_emission(0, 1);
        assert_eq!(balance_of(1), before);
    });
}

#[test]
fn withdrawing_ends_the_service_clock() {
    new_test_ext(&[1]).execute_with(|| {
        pot(1_000_000 * COIN);
        eligible(1, 100);
        assert_ok!(crate::Pallet::<Test>::begin_unbond(&1));
        advance(14 * 86_400);
        assert_ok!(crate::Pallet::<Test>::withdraw(&1));
        // Bonding again starts the 30-day clock over: the unbonded gap was not service.
        assert_ok!(crate::Pallet::<Test>::add_storage_bond(&1, 100));
        commit_gib(1, 100);
        let before = balance_of(1);
        let _ = crate::Pallet::<Test>::distribute_emission(0, 1);
        assert_eq!(balance_of(1), before);
    });
}

#[test]
fn the_minimum_bond_operator_cannot_out_earn_its_bond() {
    new_test_ext(&[1]).execute_with(|| {
        // A pot far larger than the bond could ever claim: the bond ceiling is what binds.
        pot(10_000_000 * COIN);
        eligible(1, 100);
        let before = balance_of(1);
        let _ = crate::Pallet::<Test>::distribute_emission(0, 1);
        let bond = 100 * COIN;
        let cap = Emission::<Test>::get().bond_income_cap(bond);
        assert_eq!(cap, bond * 5_000 / 10_000);
        assert_eq!(
            balance_of(1) - before,
            cap,
            "the bond ceiling binds, not the pot"
        );
        // What the ceiling refused stays owed through the usual carry path.
        assert!(EmissionCarry::<Test>::get().0 > 0);
    });
}

#[test]
fn a_larger_bond_earns_proportionally_more_up_to_the_pot_ceiling() {
    new_test_ext(&[1, 2]).execute_with(|| {
        // Pot 100,000 Coin: its 2% per-operator ceiling is 2,000, above both bond ceilings below.
        pot(100_000 * COIN);
        eligible(1, 100);
        eligible(2, 900);
        let (one, two) = (balance_of(1), balance_of(2));
        let _ = crate::Pallet::<Test>::distribute_emission(0, 1);
        let small = balance_of(1) - one;
        let large = balance_of(2) - two;
        // 100 Coin bond allows 50, a 900 Coin bond allows 450.
        assert_eq!(small, 50 * COIN);
        assert_eq!(large, 450 * COIN);
        assert_eq!(large, 9 * small, "the ceiling scales with capital at risk");
    });
}
