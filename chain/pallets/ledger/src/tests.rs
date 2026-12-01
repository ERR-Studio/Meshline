// SPDX-License-Identifier: GPL-3.0-or-later
//! Ledger behaviour: charging, escrow release, the self-payment rule, and the deletion trace.

use frame_support::{assert_err, assert_noop, assert_ok};
use meshline_chain_primitives::{hash::opaque_hash, EconomyConfig, NANO_PER_COIN};

use crate::{
    mock::*, settlement::EscrowSettlement, Economy, Error, Messages, Pallet, Rents, Settlement,
    TombstoneCount, Tombstones,
};

/// Turn the single-source cap off when a test is about something else.
fn uncapped() {
    let mut economy = EconomyConfig::ratified();
    economy.single_source_share_bp = 10_000;
    Economy::<Test>::put(economy);
}

fn envelope(seed: u8) -> [u8; 32] {
    opaque_hash(&[&[seed]])
}

/// The recipient key every escrow in these tests authorises.
const RECIPIENT_KEY: [u8; 32] = [4u8; 32];

/// What the sender commits to on chain: the key's commitment, never the key itself.
fn commitment() -> meshline_chain_primitives::Hash {
    meshline_chain_primitives::receipt::recipient_commitment(&RECIPIENT_KEY)
}

fn fee_sink_gained(before: u128) -> u128 {
    Pallet::<Test>::balance_of(&9_999) - before
}

#[test]
fn charging_a_message_moves_the_fee_and_escrows_the_provider_budget() {
    new_test_ext(&[1, 2], 10 * NANO_PER_COIN).execute_with(|| {
        let sink_before = Pallet::<Test>::balance_of(&9_999);
        let payer_before = Pallet::<Test>::balance_of(&1);
        let economy = EconomyConfig::ratified();
        assert_ok!(crate::Pallet::<Test>::charge_message(
            &1,
            envelope(7),
            commitment(),
            1024,
            2,
            1
        ));
        let fee = economy.message_fee(1024);
        let escrowed = economy.relay_fee(1024) * 2 + economy.custody_fee(1) + economy.min_escrow;
        assert_eq!(fee_sink_gained(sink_before), fee);
        assert_eq!(
            payer_before - Pallet::<Test>::balance_of(&1),
            fee + escrowed
        );
        assert_eq!(
            Pallet::<Test>::balance_of(&Pallet::<Test>::escrow_account()),
            escrowed
        );
        let escrow = Messages::<Test>::get(envelope(7)).expect("escrow exists");
        assert_eq!(escrow.payer, 1);
        assert!(!escrow.closed);
    });
}

#[test]
fn a_sender_without_funds_is_rejected() {
    new_test_ext(&[1], 1_000).execute_with(|| {
        assert!(
            crate::Pallet::<Test>::charge_message(&1, envelope(1), commitment(), 1024, 2, 1)
                .is_err()
        );
        assert!(Messages::<Test>::get(envelope(1)).is_none());
    });
}

#[test]
fn the_same_envelope_cannot_be_charged_twice() {
    new_test_ext(&[1], 10 * NANO_PER_COIN).execute_with(|| {
        assert_ok!(crate::Pallet::<Test>::charge_message(
            &1,
            envelope(2),
            commitment(),
            512,
            1,
            0
        ));
        assert_noop!(
            crate::Pallet::<Test>::charge_message(&1, envelope(2), commitment(), 512, 1, 0),
            Error::<Test>::EnvelopeExists
        );
    });
}

#[test]
fn a_relay_is_paid_inside_the_window_and_refused_after_it() {
    new_test_ext(&[1, 2], 10 * NANO_PER_COIN).execute_with(|| {
        uncapped();
        assert_ok!(crate::Pallet::<Test>::charge_message(
            &1,
            envelope(3),
            commitment(),
            2_048,
            2,
            0
        ));
        let epoch = Pallet::<Test>::epoch();
        let paid = <Pallet<Test> as EscrowSettlement<AccountId>>::settle_relay(
            &envelope(3),
            &2,
            &RECIPIENT_KEY,
            2_048,
            u128::MAX,
            epoch,
        )
        .expect("inside the window");
        assert!(paid.paid > 0);
        assert_eq!(paid.withheld, 0);
        // Three epochs later the receipt is stale and settles nothing.
        advance(4 * 86_400);
        assert_err!(
            <Pallet<Test> as EscrowSettlement<AccountId>>::settle_relay(
                &envelope(3),
                &2,
                &RECIPIENT_KEY,
                2_048,
                u128::MAX,
                epoch
            ),
            Error::<Test>::ReceiptOutOfWindow
        );
    });
}

#[test]
fn a_payer_cannot_earn_from_its_own_envelope() {
    new_test_ext(&[1], 10 * NANO_PER_COIN).execute_with(|| {
        assert_ok!(crate::Pallet::<Test>::charge_message(
            &1,
            envelope(4),
            commitment(),
            4_096,
            2,
            1
        ));
        let epoch = Pallet::<Test>::epoch();
        assert_noop!(
            <Pallet<Test> as EscrowSettlement<AccountId>>::settle_relay(
                &envelope(4),
                &1,
                &RECIPIENT_KEY,
                4_096,
                u128::MAX,
                epoch
            ),
            Error::<Test>::SelfPayment
        );
        assert_noop!(
            <Pallet<Test> as EscrowSettlement<AccountId>>::settle_custody(
                &envelope(4),
                &1,
                &RECIPIENT_KEY,
                1
            ),
            Error::<Test>::SelfPayment
        );
    });
}

#[test]
fn the_single_source_cap_withholds_the_excess() {
    new_test_ext(&[1, 2], 10 * NANO_PER_COIN).execute_with(|| {
        let mut economy = EconomyConfig::ratified();
        economy.single_source_share_bp = 100; // 1% for a visible effect
        economy.relay_cap_floor = 1; // apply the bound from the relay's first nano of income
        Economy::<Test>::put(economy);
        assert_ok!(crate::Pallet::<Test>::charge_message(
            &1,
            envelope(5),
            commitment(),
            1_048_576,
            8,
            0
        ));
        let epoch = Pallet::<Test>::epoch();
        let open = <Pallet<Test> as EscrowSettlement<AccountId>>::settle_relay(
            &envelope(5),
            &2,
            &RECIPIENT_KEY,
            1_048_576,
            u128::MAX,
            epoch,
        )
        .expect("first claim");
        assert!(open.paid > 0);
        let second = <Pallet<Test> as EscrowSettlement<AccountId>>::settle_relay(
            &envelope(5),
            &2,
            &RECIPIENT_KEY,
            1_048_576,
            u128::MAX,
            epoch,
        )
        .expect("second claim");
        assert!(
            second.withheld > 0,
            "one payer cannot fund the whole epoch income"
        );
    });
}

#[test]
fn a_tombstone_keeps_a_hash_and_a_sequence_only() {
    new_test_ext(&[1], 1_000).execute_with(|| {
        assert_ok!(crate::Pallet::<Test>::trace_deletion(&1, envelope(6)));
        let trace = Tombstones::<Test>::get(envelope(6)).expect("trace exists");
        assert_eq!(trace.seq, 0);
        assert_eq!(trace.epoch, Pallet::<Test>::epoch());
        assert_eq!(TombstoneCount::<Test>::get(), 1);
        assert_noop!(
            crate::Pallet::<Test>::trace_deletion(&1, envelope(6)),
            Error::<Test>::TombstoneExists
        );
    });
}

#[test]
fn storage_rent_pays_one_day_per_claim_and_then_runs_out() {
    new_test_ext(&[1, 2], 10 * NANO_PER_COIN).execute_with(|| {
        let shard_root = envelope(8);
        assert_ok!(crate::Pallet::<Test>::charge_storage(
            &1,
            shard_root,
            1 << 30,
            3
        ));
        assert!(Rents::<Test>::get(shard_root).is_some());
        for _ in 0..3 {
            let paid =
                <Pallet<Test> as EscrowSettlement<AccountId>>::settle_storage(&shard_root, &2)
                    .expect("day claimable");
            assert!(paid > 0);
            advance(86_400);
        }
        assert_noop!(
            <Pallet<Test> as EscrowSettlement<AccountId>>::settle_storage(&shard_root, &2),
            Error::<Test>::NothingToPay
        );
    });
}

#[test]
fn an_unclaimed_escrow_returns_to_its_payer_after_the_ttl() {
    new_test_ext(&[1], 10 * NANO_PER_COIN).execute_with(|| {
        let before = Pallet::<Test>::balance_of(&1);
        assert_ok!(crate::Pallet::<Test>::charge_message(
            &1,
            envelope(9),
            commitment(),
            1_024,
            2,
            2
        ));
        assert_noop!(
            crate::Pallet::<Test>::settle_refund(&envelope(9)),
            Error::<Test>::NotExpired
        );
        advance(7 * 86_400);
        assert_ok!(crate::Pallet::<Test>::settle_refund(&envelope(9)));
        let refunded = Pallet::<Test>::balance_of(&1);
        assert!(
            refunded < before,
            "the non-refundable fee stays with the pool"
        );
        assert!(
            Messages::<Test>::get(envelope(9))
                .expect("still stored")
                .closed
        );
        assert_eq!(
            Pallet::<Test>::balance_of(&Pallet::<Test>::escrow_account()),
            0
        );
    });
}

#[test]
fn settlement_reports_are_plain_data() {
    let settled = Settlement {
        paid: 5,
        withheld: 1,
    };
    assert_eq!(settled.paid + settled.withheld, 6);
}

#[test]
fn a_foreign_recipient_key_cannot_drain_the_escrow() {
    new_test_ext(&[1, 2], 10 * NANO_PER_COIN).execute_with(|| {
        uncapped();
        assert_ok!(crate::Pallet::<Test>::charge_message(
            &1,
            envelope(11),
            commitment(),
            1_024,
            1,
            0
        ));
        let epoch = Pallet::<Test>::epoch();
        assert_noop!(
            <Pallet<Test> as EscrowSettlement<AccountId>>::settle_relay(
                &envelope(11),
                &2,
                &[99u8; 32],
                1_024,
                u128::MAX,
                epoch
            ),
            Error::<Test>::RecipientMismatch
        );
    });
}

#[test]
fn a_second_rent_for_the_same_shard_set_is_refused() {
    new_test_ext(&[1, 2], 10 * NANO_PER_COIN).execute_with(|| {
        let shard_root = envelope(12);
        assert_ok!(crate::Pallet::<Test>::charge_storage(
            &1,
            shard_root,
            1 << 30,
            2
        ));
        assert_noop!(
            crate::Pallet::<Test>::charge_storage(&2, shard_root, 1, 1),
            Error::<Test>::RentalExists
        );
    });
}

#[test]
fn a_message_too_small_to_create_an_account_still_settles() {
    // The runtime's existential deposit is 1,000 nano; a one-hop 1-byte message escrows less.
    new_test_ext(&[1, 2], 10 * NANO_PER_COIN).execute_with(|| {
        uncapped();
        assert_ok!(crate::Pallet::<Test>::charge_message(
            &1,
            envelope(13),
            commitment(),
            1,
            1,
            0
        ));
        let epoch = Pallet::<Test>::epoch();
        let paid = <Pallet<Test> as EscrowSettlement<AccountId>>::settle_relay(
            &envelope(13),
            &2,
            &RECIPIENT_KEY,
            1,
            u128::MAX,
            epoch,
        )
        .expect("the escrow floor keeps the account alive");
        assert!(paid.paid > 0);
    });
}

#[test]
fn the_cap_bounds_one_payer_against_the_relays_actual_income() {
    new_test_ext(&[1, 3, 4], 10 * NANO_PER_COIN).execute_with(|| {
        let mut economy = EconomyConfig::ratified();
        economy.single_source_share_bp = 5_000; // 50%: visible and easy to reason about
        economy.relay_cap_floor = 1; // bind as soon as the relay has any income at all
        Economy::<Test>::put(economy);
        for (seed, payer) in [(14u8, 1u64), (15, 3), (16, 4), (17, 1)] {
            assert_ok!(crate::Pallet::<Test>::charge_message(
                &payer,
                envelope(seed),
                commitment(),
                1_048_576,
                1,
                0
            ));
        }
        let epoch = Pallet::<Test>::epoch();
        let claim = |seed: u8| {
            <Pallet<Test> as EscrowSettlement<AccountId>>::settle_relay(
                &envelope(seed),
                &2,
                &RECIPIENT_KEY,
                1_048_576,
                u128::MAX,
                epoch,
            )
            .expect("claim settles")
        };
        // With no income yet the first claim sets the baseline, so it is paid in full.
        let opening = claim(14);
        assert_eq!(opening.withheld, 0);
        let fee = opening.paid;
        // Another payer brings the relay to 2 fees, where one payer may hold at most half.
        assert_eq!(claim(15).paid, fee);
        let blocked = claim(17);
        assert_eq!(blocked.paid, 0, "one payer may not fund the whole income");
        assert_eq!(blocked.withheld, fee);
        // A third payer raises the total to 3 fees, which leaves room for the carried remainder.
        assert_eq!(claim(16).paid, fee);
        let carried = claim(17);
        assert_eq!(carried.paid, fee, "the withheld share is not forfeited");
        assert_eq!(carried.withheld, 0);
    });
}

#[test]
fn the_escrow_floor_comes_back_with_the_refund() {
    new_test_ext(&[1], 10 * NANO_PER_COIN).execute_with(|| {
        let economy = EconomyConfig::ratified();
        let before = Pallet::<Test>::balance_of(&1);
        // Zero hops and zero custody days stay below the floor, which is escrowed anyway.
        assert_ok!(crate::Pallet::<Test>::charge_message(
            &1,
            envelope(20),
            commitment(),
            0,
            0,
            0
        ));
        let escrow = Messages::<Test>::get(envelope(20)).expect("escrow exists");
        assert_eq!(escrow.floor, economy.min_escrow);
        advance(economy.escrow_ttl_secs);
        assert_ok!(crate::Pallet::<Test>::settle_refund(&envelope(20)));
        // Only the fee is kept: the floor is the sender's money and is never paid to a provider.
        assert_eq!(
            before - Pallet::<Test>::balance_of(&1),
            economy.message_fee(0)
        );
        assert_eq!(
            Pallet::<Test>::balance_of(&Pallet::<Test>::escrow_account()),
            0
        );
    });
}

#[test]
fn a_settlement_never_pays_more_than_the_remaining_entitlement() {
    new_test_ext(&[1, 2], 10 * NANO_PER_COIN).execute_with(|| {
        uncapped();
        let fee = Economy::<Test>::get().relay_fee(1_048_576);
        assert_ok!(crate::Pallet::<Test>::charge_message(
            &1,
            envelope(21),
            commitment(),
            1_048_576,
            1,
            0
        ));
        let epoch = Pallet::<Test>::epoch();
        let half = <Pallet<Test> as EscrowSettlement<AccountId>>::settle_relay(
            &envelope(21),
            &2,
            &RECIPIENT_KEY,
            1_048_576,
            fee / 2,
            epoch,
        )
        .expect("first half");
        assert_eq!(half.paid, fee / 2);
        let rest = <Pallet<Test> as EscrowSettlement<AccountId>>::settle_relay(
            &envelope(21),
            &2,
            &RECIPIENT_KEY,
            1_048_576,
            fee - half.paid,
            epoch,
        )
        .expect("the rest");
        assert_eq!(rest.paid, fee - half.paid);
    });
}

#[test]
fn the_escrow_records_the_commitment_and_refuses_another_key() {
    new_test_ext(&[1, 2], 10 * NANO_PER_COIN).execute_with(|| {
        uncapped();
        assert_ok!(crate::Pallet::<Test>::charge_message(
            &1,
            envelope(22),
            commitment(),
            1_024,
            1,
            0
        ));
        let escrow = Messages::<Test>::get(envelope(22)).expect("escrow exists");
        assert_eq!(escrow.recipient, commitment());
        assert_ne!(escrow.recipient, RECIPIENT_KEY);
        assert_noop!(
            <Pallet<Test> as EscrowSettlement<AccountId>>::settle_relay(
                &envelope(22),
                &2,
                &[5u8; 32],
                1_024,
                u128::MAX,
                Pallet::<Test>::epoch(),
            ),
            Error::<Test>::RecipientMismatch
        );
    });
}

#[test]
fn a_drained_escrow_stays_open_so_its_floor_comes_back() {
    new_test_ext(&[1, 2], 10 * NANO_PER_COIN).execute_with(|| {
        uncapped();
        // A tiny message: the floor covers the gap to the existential deposit.
        assert_ok!(crate::Pallet::<Test>::charge_message(
            &1,
            envelope(23),
            commitment(),
            1_024,
            1,
            0
        ));
        let escrow = Messages::<Test>::get(envelope(23)).expect("escrow exists");
        assert!(escrow.floor > 0);
        let epoch = Pallet::<Test>::epoch();
        let paid = <Pallet<Test> as EscrowSettlement<AccountId>>::settle_relay(
            &envelope(23),
            &2,
            &RECIPIENT_KEY,
            1_024,
            u128::MAX,
            epoch,
        )
        .expect("the relay claims its budget");
        assert_eq!(paid.paid, escrow.relay_budget);
        // Budgets gone, floor left: the escrow must not close, or the floor is stranded.
        let after = Messages::<Test>::get(envelope(23)).expect("still stored");
        assert!(!after.closed, "closing would lock the floor away");
        advance(Economy::<Test>::get().escrow_ttl_secs);
        assert_ok!(crate::Pallet::<Test>::settle_refund(&envelope(23)));
        assert_eq!(
            Messages::<Test>::get(envelope(23))
                .expect("still stored")
                .floor,
            0
        );
    });
}
