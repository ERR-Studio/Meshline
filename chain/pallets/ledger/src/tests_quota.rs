// SPDX-License-Identifier: GPL-3.0-or-later
//! The activation fee quota: what it may pay, that it cannot become money, and that it lapses.
//!
//! The two properties that make a quota a quota rather than a gift are here: it never reaches the
//! holder's balance, and it does not outlive `quota_validity_secs`.

use frame_support::{
    assert_noop, assert_ok,
    traits::fungible::{Inspect, Mutate},
};
use meshline_chain_primitives::{hash::opaque_hash, EconomyConfig, NANO_PER_COIN};

use crate::{mock::*, Economy, Error, Pallet, QuotaRedeemed, Quotas};

const QUALIFIED: u64 = 1;
const OPERATOR: u64 = 2;

fn envelope(seed: u8) -> [u8; 32] {
    opaque_hash(&[&[seed]])
}

fn commitment() -> meshline_chain_primitives::Hash {
    meshline_chain_primitives::receipt::recipient_commitment(&[4u8; 32])
}

/// Fund the pool account the way the treasury would, then grant one quota.
fn pool_and_quota(amount: u128) {
    assert_ok!(<Balances as Mutate<u64>>::mint_into(
        &QuotaPool::get(),
        amount
    ));
    assert_ok!(Pallet::<Test>::grant_quota(&QUALIFIED, amount));
}

fn balance_of(who: &u64) -> u128 {
    <Balances as Inspect<u64>>::balance(who)
}

#[test]
fn a_quota_pays_the_holders_message_fee_without_touching_their_balance() {
    new_test_ext(&[QUALIFIED], 10 * NANO_PER_COIN).execute_with(|| {
        let fee = Economy::<Test>::get().message_fee(1_024);
        pool_and_quota(10 * fee);
        let before = balance_of(&QUALIFIED);
        assert_ok!(Pallet::<Test>::charge_message(
            &QUALIFIED,
            envelope(1),
            commitment(),
            1_024,
            1,
            0
        ));
        // The fee came from the pool, so the identity's own balance only moved for the escrow.
        let economy = Economy::<Test>::get();
        assert_eq!(
            before - balance_of(&QUALIFIED),
            economy.relay_fee(1_024) + economy.min_escrow
        );
        assert_eq!(Pallet::<Test>::quota_of(&QUALIFIED).remaining, 9 * fee);
        // And the Coin landed on the operator side, not on the identity.
        assert_eq!(balance_of(&FeePool::get()), fee);
    });
}

#[test]
fn a_quota_pays_storage_rent() {
    new_test_ext(&[QUALIFIED], 1_000).execute_with(|| {
        let economy = Economy::<Test>::get();
        let rent = economy.storage_rent(1 << 30, 2);
        pool_and_quota(rent);
        assert_ok!(Pallet::<Test>::charge_storage(
            &QUALIFIED,
            opaque_hash(&[&[9]]),
            1 << 30,
            2
        ));
        assert_eq!(Pallet::<Test>::quota_of(&QUALIFIED).remaining, 0);
        // The identity had 1,000 nano and needed none of it.
        assert_eq!(balance_of(&QUALIFIED), 1_000);
    });
}

#[test]
fn a_quota_never_becomes_a_balance() {
    new_test_ext(&[QUALIFIED, OPERATOR], 10 * NANO_PER_COIN).execute_with(|| {
        let fee = Economy::<Test>::get().message_fee(0);
        pool_and_quota(5 * fee);
        let mine = balance_of(&QUALIFIED);
        let other = balance_of(&OPERATOR);
        for seed in 0..3u8 {
            assert_ok!(Pallet::<Test>::charge_message(
                &QUALIFIED,
                envelope(seed),
                commitment(),
                0,
                0,
                0
            ));
        }
        // No path turns quota into spendable Coin for the holder or anyone else: the only movement
        // is the refundable escrow floor each message needs.
        let floor = Economy::<Test>::get().min_escrow;
        assert_eq!(balance_of(&QUALIFIED), mine - 3 * floor);
        assert_eq!(balance_of(&OPERATOR), other);
        assert_eq!(balance_of(&FeePool::get()), 3 * fee);
        assert_eq!(Pallet::<Test>::quota_of(&QUALIFIED).remaining, 2 * fee);
    });
}

#[test]
fn a_quota_lapses_after_its_validity_window() {
    new_test_ext(&[QUALIFIED], 1_000 * NANO_PER_COIN).execute_with(|| {
        let economy = Economy::<Test>::get();
        pool_and_quota(economy.message_fee(0) * 2);
        advance(economy.quota_validity_secs + 1);
        assert_eq!(Pallet::<Test>::quota_of(&QUALIFIED).remaining, 0);
        // A lapsed quota is simply not consulted: the fee falls back to the identity's balance.
        let before = balance_of(&QUALIFIED);
        assert_ok!(Pallet::<Test>::charge_message(
            &QUALIFIED,
            envelope(7),
            commitment(),
            0,
            0,
            0
        ));
        assert_eq!(
            before - balance_of(&QUALIFIED),
            economy.message_fee(0) + economy.min_escrow,
            "the fee falls back to the balance, plus the refundable escrow floor"
        );
        assert_eq!(balance_of(&FeePool::get()), economy.message_fee(0));
    });
}

#[test]
fn a_lapsed_quota_can_be_dropped_by_anyone_but_only_then() {
    new_test_ext(&[QUALIFIED], NANO_PER_COIN).execute_with(|| {
        pool_and_quota(NANO_PER_COIN);
        assert_noop!(
            Pallet::<Test>::drop_lapsed_quota(&QUALIFIED),
            Error::<Test>::QuotaStillValid
        );
        advance(Economy::<Test>::get().quota_validity_secs + 1);
        assert_ok!(Pallet::<Test>::drop_lapsed_quota(&QUALIFIED));
        assert!(Quotas::<Test>::get(QUALIFIED).is_none());
    });
}

#[test]
fn a_quota_is_granted_once_per_identity() {
    new_test_ext(&[QUALIFIED], NANO_PER_COIN).execute_with(|| {
        pool_and_quota(NANO_PER_COIN);
        assert_noop!(
            Pallet::<Test>::grant_quota(&QUALIFIED, NANO_PER_COIN),
            Error::<Test>::QuotaExists
        );
    });
}

#[test]
fn the_pool_never_pays_more_than_it_holds() {
    new_test_ext(&[QUALIFIED], 1_000 * NANO_PER_COIN).execute_with(|| {
        let fee = Economy::<Test>::get().message_fee(0);
        // Granted more than the pool actually holds: the grant is a promise, the pool is the limit.
        assert_ok!(Pallet::<Test>::grant_quota(&QUALIFIED, 100 * fee));
        assert_ok!(<Balances as Mutate<u64>>::mint_into(&QuotaPool::get(), fee));
        let before = balance_of(&QUALIFIED);
        assert_ok!(Pallet::<Test>::charge_message(
            &QUALIFIED,
            envelope(8),
            commitment(),
            0,
            0,
            0
        ));
        assert_eq!(QuotaRedeemed::<Test>::get(), fee);
        // The identity paid only the escrow floor; the fee itself came from the pool.
        assert_eq!(
            before - balance_of(&QUALIFIED),
            Economy::<Test>::get().min_escrow
        );
    });
}

#[test]
fn an_identity_cannot_spend_someone_elses_quota() {
    new_test_ext(&[QUALIFIED, OPERATOR], 10 * NANO_PER_COIN).execute_with(|| {
        pool_and_quota(Economy::<Test>::get().message_fee(0) * 2);
        let granted = Pallet::<Test>::quota_of(&QUALIFIED).remaining;
        assert_ok!(Pallet::<Test>::charge_message(
            &OPERATOR,
            envelope(9),
            commitment(),
            0,
            0,
            0
        ));
        // The quota follows the identity that holds it, not the message.
        assert_eq!(Pallet::<Test>::quota_of(&QUALIFIED).remaining, granted);
        assert_eq!(Pallet::<Test>::quota_of(&OPERATOR).remaining, 0);
    });
}

#[test]
fn the_pool_budget_caps_a_redemption() {
    new_test_ext(&[QUALIFIED], 10 * NANO_PER_COIN).execute_with(|| {
        let fee = Economy::<Test>::get().message_fee(0);
        pool_and_quota(10 * fee);
        HEADROOM.with(|headroom| headroom.set(fee / 2));
        assert_ok!(Pallet::<Test>::charge_message(
            &QUALIFIED,
            envelope(10),
            commitment(),
            0,
            0,
            0
        ));
        // Only half the fee came from the pool; the budget stopped it there.
        assert_eq!(
            Pallet::<Test>::quota_of(&QUALIFIED).remaining,
            10 * fee - fee / 2
        );
        assert_eq!(QuotaRedeemed::<Test>::get(), fee / 2);
        HEADROOM.with(|headroom| headroom.set(u128::MAX));
    });
}

#[test]
fn a_receipt_cannot_claim_more_bytes_than_the_envelope_funded() {
    use crate::settlement::EscrowSettlement;
    new_test_ext(&[1, 2], 10 * NANO_PER_COIN).execute_with(|| {
        let mut economy = EconomyConfig::ratified();
        economy.single_source_share_bp = 10_000;
        crate::Economy::<Test>::put(economy);
        assert_ok!(Pallet::<Test>::charge_message(
            &1,
            envelope(30),
            commitment(),
            1_024,
            2,
            0
        ));
        // Claiming far more ciphertext than the payer funded is how reward weight would be farmed.
        assert_noop!(
            <Pallet<Test> as EscrowSettlement<AccountId>>::settle_relay(
                &envelope(30),
                &2,
                &[4u8; 32],
                1_000_000,
                u128::MAX,
                Pallet::<Test>::epoch(),
            ),
            Error::<Test>::BytesExceedEnvelope
        );
    });
}
