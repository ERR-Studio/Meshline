// SPDX-License-Identifier: GPL-3.0-or-later
//! The release curve as the pallet sees it: months, allowances and the cap.

use meshline_chain_primitives::{TreasuryConfig, NANO_PER_COIN};

use frame_support::assert_noop;

use crate::{mock::*, Error, Pallet, Policy};

const COIN: u128 = NANO_PER_COIN;

#[test]
fn the_month_counter_starts_at_one_and_advances_by_calendar_month() {
    new_test_ext().execute_with(|| {
        assert_eq!(Pallet::<Test>::month_now(), 1);
        advance(MONTH_SECS);
        assert_eq!(Pallet::<Test>::month_now(), 2);
        advance(11 * MONTH_SECS);
        assert_eq!(Pallet::<Test>::month_now(), 13);
    });
}

#[test]
fn the_monthly_allowance_follows_the_ratified_table() {
    new_test_ext().execute_with(|| {
        let policy = TreasuryConfig::ratified();
        assert_eq!(policy.monthly_cap_bp, 200);
        // Bootstrap: the month's step, which sits below the 6M window cap.
        assert_eq!(Pallet::<Test>::allowance_now(), 5_000_000 * COIN);
        // With the plan followed up to month 24, month 25 owes only its own stabilization step.
        crate::ReleasedTotal::<Test>::put(120_000_000 * COIN);
        advance(24 * MONTH_SECS);
        Pallet::<Test>::roll_window();
        assert_eq!(Pallet::<Test>::month_now(), 25);
        assert_eq!(Pallet::<Test>::allowance_now(), 2_500_000 * COIN);
    });
}

#[test]
fn a_missed_month_carries_forward_up_to_one_window() {
    new_test_ext().execute_with(|| {
        // Twenty-four months with nothing released: the whole bootstrap tranche is owed, but a single
        // 30-day window may not pay out more than 2% of the genesis balance.
        advance(23 * MONTH_SECS);
        assert_eq!(Pallet::<Test>::month_now(), 24);
        assert_eq!(Pallet::<Test>::allowance_now(), 6_000_000 * COIN);
        Pallet::<Test>::record_outflow(6_000_000 * COIN);
        advance(MONTH_SECS);
        Pallet::<Test>::roll_window();
        assert_eq!(Pallet::<Test>::allowance_now(), 6_000_000 * COIN);
    });
}

#[test]
fn the_cap_is_on_the_genesis_balance_not_the_current_one() {
    new_test_ext().execute_with(|| {
        // Burning the balance must not shrink the window, otherwise the cap and the plan would fight
        // and the plan could never finish (ADR-0003 §3).
        use frame_support::traits::fungible::{Inspect, Mutate};
        let account = Pallet::<Test>::account();
        let current = <crate::mock::Balances as Inspect<u64>>::balance(&account);
        <crate::mock::Balances as Mutate<u64>>::burn_from(
            &account,
            current - 100_000_000 * COIN,
            frame_support::traits::tokens::Preservation::Expendable,
            frame_support::traits::tokens::Precision::Exact,
            frame_support::traits::tokens::Fortitude::Force,
        )
        .expect("burn down to the test balance");
        assert_eq!(Pallet::<Test>::allowance_now(), 5_000_000 * COIN);
        assert_noop!(
            Pallet::<Test>::ensure_within_allowance(6_000_000 * COIN + 1),
            Error::<Test>::ExceedsReleaseCap
        );
    });
}

#[test]
fn guaranteed_bonds_are_capped_at_a_fifth_of_the_balance() {
    new_test_ext().execute_with(|| {
        let policy = Policy::<Test>::get();
        let balance = Pallet::<Test>::balance();
        assert_eq!(
            Pallet::<Test>::guarantee_headroom(),
            balance * u128::from(policy.guarantee_cap_bp) / 10_000
        );
        crate::Guarantees::<Test>::put(balance / 10);
        assert_eq!(
            Pallet::<Test>::guarantee_headroom(),
            balance * u128::from(policy.guarantee_cap_bp) / 10_000 - balance / 10
        );
    });
}
