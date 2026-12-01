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
const RECIPIENT: [u8; 32] = [4u8; 32];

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
            RECIPIENT,
            1024,
            2,
            1
        ));
        let fee = economy.message_fee(1024);
        let escrowed = economy.relay_fee(1024) * 2 + economy.custody_fee(1);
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
            crate::Pallet::<Test>::charge_message(&1, envelope(1), RECIPIENT, 1024, 2, 1).is_err()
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
            RECIPIENT,
            512,
            1,
            0
        ));
        assert_noop!(
            crate::Pallet::<Test>::charge_message(&1, envelope(2), RECIPIENT, 512, 1, 0),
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
            RECIPIENT,
            2_048,
            2,
            0
        ));
        let epoch = Pallet::<Test>::epoch();
        let paid = <Pallet<Test> as EscrowSettlement<AccountId>>::settle_relay(
            &envelope(3),
            &2,
            &RECIPIENT,
            2_048,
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
                &RECIPIENT,
                2_048,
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
            RECIPIENT,
            4_096,
            2,
            1
        ));
        let epoch = Pallet::<Test>::epoch();
        assert_noop!(
            <Pallet<Test> as EscrowSettlement<AccountId>>::settle_relay(
                &envelope(4),
                &1,
                &RECIPIENT,
                4_096,
                epoch
            ),
            Error::<Test>::SelfPayment
        );
        assert_noop!(
            <Pallet<Test> as EscrowSettlement<AccountId>>::settle_custody(
                &envelope(4),
                &1,
                &RECIPIENT,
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
        Economy::<Test>::put(economy);
        assert_ok!(crate::Pallet::<Test>::charge_message(
            &1,
            envelope(5),
            RECIPIENT,
            1_048_576,
            8,
            0
        ));
        let epoch = Pallet::<Test>::epoch();
        let open = <Pallet<Test> as EscrowSettlement<AccountId>>::settle_relay(
            &envelope(5),
            &2,
            &RECIPIENT,
            1_048_576,
            epoch,
        )
        .expect("first claim");
        assert!(open.paid > 0);
        let second = <Pallet<Test> as EscrowSettlement<AccountId>>::settle_relay(
            &envelope(5),
            &2,
            &RECIPIENT,
            1_048_576,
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
            RECIPIENT,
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
            RECIPIENT,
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
            RECIPIENT,
            1,
            1,
            0
        ));
        let epoch = Pallet::<Test>::epoch();
        let paid = <Pallet<Test> as EscrowSettlement<AccountId>>::settle_relay(
            &envelope(13),
            &2,
            &RECIPIENT,
            1,
            epoch,
        )
        .expect("the escrow floor keeps the account alive");
        assert!(paid.paid > 0);
    });
}

#[test]
fn the_cap_carries_what_it_withholds_to_the_next_claim() {
    new_test_ext(&[1, 2, 3], 10 * NANO_PER_COIN).execute_with(|| {
        let mut economy = EconomyConfig::ratified();
        economy.single_source_share_bp = 5_000; // 50%: visible and easy to reason about
        Economy::<Test>::put(economy);
        assert_ok!(crate::Pallet::<Test>::charge_message(
            &1,
            envelope(14),
            RECIPIENT,
            1_048_576,
            1,
            0
        ));
        let epoch = Pallet::<Test>::epoch();
        let first = <Pallet<Test> as EscrowSettlement<AccountId>>::settle_relay(
            &envelope(14),
            &2,
            &RECIPIENT,
            1_048_576,
            epoch,
        )
        .expect("first claim");
        assert!(first.withheld > 0);
        // A second payer grows the relay's income, making room for the carried remainder.
        assert_ok!(crate::Pallet::<Test>::charge_message(
            &3,
            envelope(15),
            RECIPIENT,
            1_048_576,
            1,
            0
        ));
        let _ = <Pallet<Test> as EscrowSettlement<AccountId>>::settle_relay(
            &envelope(15),
            &2,
            &RECIPIENT,
            1_048_576,
            epoch,
        )
        .expect("second payer");
        let carried = <Pallet<Test> as EscrowSettlement<AccountId>>::settle_relay(
            &envelope(14),
            &2,
            &RECIPIENT,
            1_048_576,
            epoch,
        )
        .expect("carried claim");
        assert!(carried.paid > 0, "the withheld share is not forfeited");
    });
}
