// SPDX-License-Identifier: GPL-3.0-or-later
//! Bonding, activation, and the unbond cooldown.

use frame_support::{assert_noop, assert_ok};
use meshline_chain_primitives::{EconomyConfig, NANO_PER_COIN};

use crate::{mock::*, Bonds, Error, LastProof, Pallet, Revoked, UnbondAt};

#[test]
fn bonding_holds_exactly_the_ratified_amount() {
    new_test_ext(&[1]).execute_with(|| {
        let economy = EconomyConfig::ratified();
        assert_ok!(crate::Pallet::<Test>::add_relay_bond(&1, 2));
        assert_ok!(crate::Pallet::<Test>::add_storage_bond(&1, 3));
        let expected = economy.relay_bond(2) + economy.storage_bond(3);
        assert_eq!(Pallet::<Test>::held(&1), expected);
        let bond = Bonds::<Test>::get(1);
        assert_eq!(bond.relay_slots, 2);
        assert_eq!(bond.storage_gib, 3);
    });
}

#[test]
fn a_bond_bigger_than_the_balance_is_refused() {
    new_test_ext(&[1]).execute_with(|| {
        // 1000 Coin of funds cannot cover 200 relay slots at 10 Coin each.
        assert!(crate::Pallet::<Test>::add_relay_bond(&1, 200).is_err());
        assert_eq!(Pallet::<Test>::held(&1), 0);
    });
}

#[test]
fn activation_needs_the_bond_and_grants_the_quota_once() {
    new_test_ext(&[1]).execute_with(|| {
        let economy = EconomyConfig::ratified();
        let balance_before = crate::mock::Balances::free_balance(1);
        assert_ok!(crate::Pallet::<Test>::activate(&1));
        assert_eq!(Pallet::<Test>::held(&1), economy.bond_activation);
        // The bond is a hold, so free balance drops by exactly that and nothing else moves: the
        // quota is not money the identity can hold.
        assert_eq!(
            balance_before - crate::mock::Balances::free_balance(1),
            economy.bond_activation
        );
        let quota = crate::mock::Ledger::quota_of(&1);
        assert_eq!(quota.granted, economy.activation_quota);
        assert_eq!(quota.remaining, economy.activation_quota);
        assert!(Bonds::<Test>::get(1).activated);
        assert_noop!(
            crate::Pallet::<Test>::activate(&1),
            Error::<Test>::AlreadyActivated
        );
    });
}

#[test]
fn the_activation_bond_is_locked_for_the_longer_activation_window() {
    new_test_ext(&[1]).execute_with(|| {
        let economy = EconomyConfig::ratified();
        assert_ok!(crate::Pallet::<Test>::activate(&1));
        assert_ok!(crate::Pallet::<Test>::begin_unbond(&1));
        // 14 days would be the ordinary unbond cooldown; an activated identity waits 90.
        advance(economy.unbond_cooldown_secs);
        assert_noop!(
            crate::Pallet::<Test>::withdraw(&1),
            Error::<Test>::UnbondTooEarly
        );
        advance(economy.activation_lock_secs - economy.unbond_cooldown_secs);
        assert_ok!(crate::Pallet::<Test>::withdraw(&1));
    });
}

#[test]
fn an_identity_that_cannot_post_the_bond_gets_no_subsidy() {
    new_test_ext(&[]).execute_with(|| {
        // Account 42 holds nothing, so the hold fails before any treasury transfer.
        assert!(crate::Pallet::<Test>::activate(&42).is_err());
        assert_eq!(crate::mock::Balances::free_balance(42), 0);
    });
}

#[test]
fn unbonding_waits_out_the_cooldown() {
    new_test_ext(&[1]).execute_with(|| {
        assert_ok!(crate::Pallet::<Test>::add_relay_bond(&1, 1));
        assert_ok!(crate::Pallet::<Test>::begin_unbond(&1));
        assert!(UnbondAt::<Test>::get(1).is_some());
        assert_noop!(
            crate::Pallet::<Test>::withdraw(&1),
            Error::<Test>::UnbondTooEarly
        );
        advance(EconomyConfig::ratified().unbond_cooldown_secs);
        assert_ok!(crate::Pallet::<Test>::withdraw(&1));
        assert_eq!(Pallet::<Test>::held(&1), 0);
        assert!(Bonds::<Test>::get(1).is_empty());
    });
}

#[test]
fn a_storage_provider_is_registered_once_however_often_it_bonds() {
    new_test_ext(&[1]).execute_with(|| {
        assert_ok!(crate::Pallet::<Test>::add_storage_bond(&1, 1));
        assert_ok!(crate::Pallet::<Test>::add_storage_bond(&1, 1));
        assert_eq!(crate::Providers::<Test>::get().len(), 1);
    });
}

#[test]
fn a_relay_only_account_is_never_audited_for_storage() {
    new_test_ext(&[1]).execute_with(|| {
        assert_ok!(crate::Pallet::<Test>::add_relay_bond(&1, 1));
        assert_ok!(crate::Pallet::<Test>::activate(&1));
        assert!(
            crate::Providers::<Test>::get().is_empty(),
            "a relay has no storage to prove, so the absence sweep must not see it"
        );
    });
}

#[test]
fn withdrawing_a_storage_bond_retires_the_audit_entry() {
    new_test_ext(&[1]).execute_with(|| {
        assert_ok!(crate::Pallet::<Test>::add_storage_bond(&1, 1));
        assert_ok!(crate::Pallet::<Test>::begin_unbond(&1));
        advance(EconomyConfig::ratified().unbond_cooldown_secs);
        assert_ok!(crate::Pallet::<Test>::withdraw(&1));
        assert!(crate::Providers::<Test>::get().is_empty());
        assert!(!crate::Activated::<Test>::contains_key(1));
    });
}

#[test]
fn withdrawing_does_not_reset_activation_eligibility() {
    new_test_ext(&[1]).execute_with(|| {
        let economy = EconomyConfig::ratified();
        assert_ok!(crate::Pallet::<Test>::activate(&1));
        assert_ok!(crate::Pallet::<Test>::begin_unbond(&1));
        advance(economy.activation_lock_secs);
        assert_ok!(crate::Pallet::<Test>::withdraw(&1));
        assert_noop!(
            crate::Pallet::<Test>::activate(&1),
            Error::<Test>::AlreadyActivated
        );
    });
}

#[test]
fn a_revoked_provider_holds_no_earnable_capacity() {
    new_test_ext(&[1]).execute_with(|| {
        assert_ok!(crate::Pallet::<Test>::add_relay_bond(&1, 1));
        assert_ok!(crate::Pallet::<Test>::ensure_relay_capacity(&1));
        Revoked::<Test>::insert(1, ());
        assert_noop!(
            crate::Pallet::<Test>::ensure_relay_capacity(&1),
            Error::<Test>::CapacityRevoked
        );
        assert!(LastProof::<Test>::get(1).is_none());
    });
}

#[test]
fn the_bond_value_matches_the_parts() {
    new_test_ext(&[1]).execute_with(|| {
        let economy = EconomyConfig::ratified();
        let bond = crate::Bond {
            relay_slots: 1,
            storage_gib: 2,
            activated: true,
        };
        assert_eq!(
            Pallet::<Test>::bond_value(&bond),
            economy.relay_bond(1) + economy.storage_bond(2) + economy.bond_activation
        );
        assert!(Pallet::<Test>::bond_value(&bond) < 1_000 * NANO_PER_COIN);
    });
}

#[test]
fn activating_after_scheduling_an_unbond_extends_the_lock() {
    new_test_ext(&[1]).execute_with(|| {
        let economy = EconomyConfig::ratified();
        // The bypass this guards: bond, schedule, wait out the short cooldown, activate, withdraw
        // immediately — and keep a 90-day quota with no capital behind it.
        assert_ok!(crate::Pallet::<Test>::add_storage_bond(&1, 1));
        assert_ok!(crate::Pallet::<Test>::begin_unbond(&1));
        assert_ok!(crate::Pallet::<Test>::activate(&1));
        advance(economy.unbond_cooldown_secs);
        assert_noop!(
            crate::Pallet::<Test>::withdraw(&1),
            Error::<Test>::UnbondTooEarly
        );
        advance(economy.activation_lock_secs - economy.unbond_cooldown_secs);
        assert_ok!(crate::Pallet::<Test>::withdraw(&1));
    });
}
