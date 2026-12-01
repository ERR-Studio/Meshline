//! The contribution pool's distribution: who is eligible, how the pot is weighted, what is capped.

use frame_support::{assert_ok, traits::fungible::Mutate};
use meshline_chain_primitives::{EmissionConfig, NANO_PER_COIN};

use crate::{mock::*, Emission, EmissionCarry, Emitted, Pallet};

const COIN: u128 = NANO_PER_COIN;

/// Fund the reward pool and put an emission curve in place with a one-epoch tier, so a test does not
/// need to reason about where it sits in the four-year table.
fn pot(funded: u128) {
    assert_ok!(<Balances as Mutate<u64>>::mint_into(
        &RewardPool::get(),
        funded
    ));
    let mut cfg = EmissionConfig::ratified();
    cfg.tier_epochs = 1;
    cfg.tier_denominator = 1;
    Emission::<Test>::put(cfg);
}

fn balance_of(who: u64) -> u128 {
    crate::mock::Balances::free_balance(who)
}

/// An operator that passes every eligibility rule: a 100 Coin storage bond, 30 days in service, and
/// one accepted proof.
fn eligible(who: u64, gib: u32) {
    assert_ok!(crate::Pallet::<Test>::add_storage_bond(&who, gib));
    crate::InServiceAt::<Test>::insert(who, Pallet::<Test>::now_secs());
    crate::LastProof::<Test>::insert(who, 1);
    advance(30 * 86_400);
}

#[test]
fn an_epoch_pays_the_validator_slice_and_then_the_operators() {
    new_test_ext(&[1, 2]).execute_with(|| {
        pot(1_000_000 * COIN);
        eligible(1, 100);
        eligible(2, 100);
        let (one, two) = (balance_of(1), balance_of(2));
        let _ = crate::Pallet::<Test>::distribute_emission(0);
        // 15% of the pool balance goes to the validator slice.
        assert_eq!(balance_of(7_780), 150_000 * COIN);
        // The operator pot is 85%, and each of two operators is capped at 2% of it.
        let pot = 850_000 * COIN;
        let ceiling = pot * 200 / 10_000;
        assert_eq!(balance_of(1) - one, ceiling);
        assert_eq!(balance_of(2) - two, ceiling);
        assert_eq!(Emitted::<Test>::get(), 150_000 * COIN + 2 * ceiling);
        // The ceiling's remainder is carried for a later epoch, not destroyed.
        let (carried, _) = EmissionCarry::<Test>::get();
        assert_eq!(carried, pot - 2 * ceiling);
    });
}

#[test]
fn the_median_clamp_bounds_a_whales_weight() {
    // Unit-level, because end to end the 2% ceiling hides the clamp: with a realistic pot any single
    // operator is capped before the clustering rule can be seen.
    let cfg = EmissionConfig::ratified();
    let weights = Pallet::<Test>::clamped_weights(&[100, 100, 100, 1_000], &cfg);
    assert_eq!(weights, alloc::vec![100, 100, 100, 400]);
    // A single operator is never clamped below its own capacity.
    assert_eq!(
        Pallet::<Test>::clamped_weights(&[1_000], &cfg),
        alloc::vec![1_000]
    );
}

#[test]
fn the_two_percent_ceiling_caps_any_single_operator() {
    new_test_ext(&[1]).execute_with(|| {
        pot(1_000_000 * COIN);
        eligible(1, 900);
        let before = balance_of(1);
        let _ = crate::Pallet::<Test>::distribute_emission(0);
        let pot = 850_000 * COIN;
        assert_eq!(balance_of(1) - before, pot * 200 / 10_000);
    });
}

#[test]
fn an_under_bonded_operator_earns_nothing() {
    new_test_ext(&[1]).execute_with(|| {
        pot(1_000_000 * COIN);
        // 10 GiB is a 10 Coin bond, below the 100 Coin floor.
        eligible(1, 10);
        let before = balance_of(1);
        let _ = crate::Pallet::<Test>::distribute_emission(0);
        assert_eq!(balance_of(1), before);
    });
}

#[test]
fn an_operator_without_a_pass_rate_earns_nothing() {
    new_test_ext(&[1]).execute_with(|| {
        pot(1_000_000 * COIN);
        assert_ok!(crate::Pallet::<Test>::add_storage_bond(&1, 100));
        crate::InServiceAt::<Test>::insert(1, Pallet::<Test>::now_secs());
        // Never proved: no pass rate to be had.
        advance(30 * 86_400);
        let before = balance_of(1);
        let _ = crate::Pallet::<Test>::distribute_emission(0);
        assert_eq!(balance_of(1), before);
    });
}

#[test]
fn an_operator_inside_its_service_window_earns_nothing() {
    new_test_ext(&[1]).execute_with(|| {
        pot(1_000_000 * COIN);
        assert_ok!(crate::Pallet::<Test>::add_storage_bond(&1, 100));
        crate::InServiceAt::<Test>::insert(1, Pallet::<Test>::now_secs());
        crate::LastProof::<Test>::insert(1, 1);
        // Only 29 days: one short of the ratified 30.
        advance(29 * 86_400);
        let before = balance_of(1);
        let _ = crate::Pallet::<Test>::distribute_emission(0);
        assert_eq!(balance_of(1), before);
    });
}
