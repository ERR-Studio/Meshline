//! The release curve as the pallet sees it: months, allowances and the cap.

use meshline_chain_primitives::{TreasuryConfig, NANO_PER_COIN};

use crate::{mock::*, Pallet, Policy};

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
        assert_eq!(Pallet::<Test>::allowance_now(), 5_000_000 * COIN);
        advance(11 * MONTH_SECS);
        assert_eq!(Pallet::<Test>::month_now(), 12);
        assert_eq!(Pallet::<Test>::allowance_now(), 5_000_000 * COIN);
        advance(13 * MONTH_SECS);
        assert_eq!(Pallet::<Test>::month_now(), 25);
        assert_eq!(Pallet::<Test>::allowance_now(), 2_500_000 * COIN);
        assert_eq!(policy.monthly_cap_bp, 200);
    });
}

#[test]
fn the_cap_binds_once_the_treasury_shrinks() {
    new_test_ext().execute_with(|| {
        // Burn most of the balance so 2% is below the scheduled step.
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
        assert_eq!(Pallet::<Test>::allowance_now(), 2_000_000 * COIN);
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
