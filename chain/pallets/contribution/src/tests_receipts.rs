// SPDX-License-Identifier: GPL-3.0-or-later
//! Relay settlement: signatures, the 72-hour window, replay, and inclusion proofs.

use codec::Encode;
use frame_support::{assert_noop, assert_ok, BoundedVec};
use meshline_chain_primitives::{merkle_root, sibling_path, Hash};
use sp_core::{ed25519, Pair};

use crate::{mock::*, types::RelayReceipt, verifier, Error, Pallet, ReceiptBatches, UsedReceipts};

const RELAY: u64 = 2;
const PAYER: u64 = 1;
const PROVIDER: u64 = 3;

fn envelope(seed: u8) -> Hash {
    [seed; 32]
}

fn receipt(envelope_id: Hash, bytes: u64, epoch: u32, recipient: &ed25519::Pair) -> RelayReceipt {
    let mut receipt = RelayReceipt {
        envelope: envelope_id,
        relay_epoch_key: meshline_chain_primitives::receipt::relay_epoch_key(
            &RELAY.encode(),
            epoch,
        ),
        bytes,
        epoch,
        recipient_key: recipient.public().0,
        signature: [0u8; 64],
    };
    receipt.signature = *recipient.sign(&verifier::relay_digest(&receipt)).as_ref();
    receipt
}

/// Open a message escrow that pays for one hop of `bytes` on envelope `seed`.
/// Turn the single-source cap off when a test is about something else.
fn uncapped() {
    let mut economy = meshline_chain_primitives::EconomyConfig::ratified();
    economy.single_source_share_bp = 10_000;
    pallet_meshline_ledger::Economy::<Test>::put(economy);
}

/// What a sender commits to on chain: the recipient key's commitment, never the key itself.
fn commitment() -> meshline_chain_primitives::Hash {
    meshline_chain_primitives::receipt::recipient_commitment(&recipient_pair().public().0)
}

fn recipient_pair() -> ed25519::Pair {
    ed25519::Pair::from_seed(&[7u8; 32])
}

fn escrow_for(seed: u8, bytes: u32) {
    assert_ok!(crate::mock::Ledger::send_message(
        RuntimeOrigin::signed(PAYER),
        envelope(seed),
        commitment(),
        bytes,
        1,
        0,
    ));
}

fn batch(items: alloc::vec::Vec<RelayReceipt>) -> crate::pallet::ReceiptsOf {
    BoundedVec::try_from(items).expect("within MAX_RECEIPTS")
}

#[test]
fn an_honest_batch_settles_and_records_its_root() {
    new_test_ext(&[PAYER, RELAY]).execute_with(|| {
        uncapped();
        assert_ok!(crate::Pallet::<Test>::add_relay_bond(&RELAY, 1));
        escrow_for(1, 1_024);
        let epoch = Pallet::<Test>::epoch_now();
        let recipient = recipient_pair();
        let item = receipt(envelope(1), 1_024, epoch, &recipient);
        let before = crate::mock::Balances::free_balance(RELAY);
        assert_ok!(crate::Pallet::<Test>::settle_batch(
            &RELAY,
            epoch,
            batch(alloc::vec![item.clone()])
        ));
        assert!(crate::mock::Balances::free_balance(RELAY) > before);
        let record = ReceiptBatches::<Test>::get((epoch, RELAY, 0)).expect("batch stored");
        assert_eq!(record.root, merkle_root(&[verifier::relay_digest(&item)]));
        assert_eq!(record.count, 1);
        assert_eq!(record.bytes, 1_024);
        assert!(UsedReceipts::<Test>::contains_key(verifier::relay_digest(
            &item
        )));
    });
}

#[test]
fn a_forged_signature_buys_nothing() {
    new_test_ext(&[PAYER, RELAY]).execute_with(|| {
        assert_ok!(crate::Pallet::<Test>::add_relay_bond(&RELAY, 1));
        escrow_for(1, 1_024);
        let epoch = Pallet::<Test>::epoch_now();
        let honest = recipient_pair();
        let forger = ed25519::Pair::from_seed(&[8u8; 32]);
        let mut item = receipt(envelope(1), 1_024, epoch, &honest);
        item.signature = *forger.sign(&verifier::relay_digest(&item)).as_ref();
        assert_noop!(
            crate::Pallet::<Test>::settle_batch(&RELAY, epoch, batch(alloc::vec![item])),
            Error::<Test>::ReceiptSignatureInvalid
        );
    });
}

#[test]
fn the_same_receipt_cannot_be_settled_twice() {
    new_test_ext(&[PAYER, RELAY]).execute_with(|| {
        uncapped();
        assert_ok!(crate::Pallet::<Test>::add_relay_bond(&RELAY, 1));
        escrow_for(1, 1_024);
        let epoch = Pallet::<Test>::epoch_now();
        let recipient = recipient_pair();
        let item = receipt(envelope(1), 1_024, epoch, &recipient);
        assert_ok!(crate::Pallet::<Test>::settle_batch(
            &RELAY,
            epoch,
            batch(alloc::vec![item.clone()])
        ));
        assert_noop!(
            crate::Pallet::<Test>::settle_batch(&RELAY, epoch, batch(alloc::vec![item])),
            Error::<Test>::ReceiptAlreadyUsed
        );
    });
}

#[test]
fn a_receipt_past_the_72_hour_window_is_refused() {
    new_test_ext(&[PAYER, RELAY]).execute_with(|| {
        assert_ok!(crate::Pallet::<Test>::add_relay_bond(&RELAY, 1));
        escrow_for(1, 1_024);
        let epoch = Pallet::<Test>::epoch_now();
        let recipient = recipient_pair();
        let item = receipt(envelope(1), 1_024, epoch, &recipient);
        advance(4 * EPOCH_SECS);
        assert_noop!(
            crate::Pallet::<Test>::settle_batch(&RELAY, epoch, batch(alloc::vec![item])),
            Error::<Test>::ReceiptWindowClosed
        );
    });
}

#[test]
fn a_relay_without_a_bonded_slot_earns_nothing() {
    new_test_ext(&[PAYER, RELAY]).execute_with(|| {
        escrow_for(1, 1_024);
        let epoch = Pallet::<Test>::epoch_now();
        let recipient = recipient_pair();
        let item = receipt(envelope(1), 1_024, epoch, &recipient);
        assert_noop!(
            crate::Pallet::<Test>::settle_batch(&RELAY, epoch, batch(alloc::vec![item])),
            Error::<Test>::NoRelaySlot
        );
    });
}

#[test]
fn a_relay_cannot_settle_receipts_it_signed_itself_against_its_own_escrow() {
    new_test_ext(&[PAYER, RELAY]).execute_with(|| {
        assert_ok!(crate::Pallet::<Test>::add_relay_bond(&PAYER, 1));
        escrow_for(1, 1_024);
        let epoch = Pallet::<Test>::epoch_now();
        let recipient = recipient_pair();
        let item = receipt(envelope(1), 1_024, epoch, &recipient);
        // PAYER is both the sender and the relay: the ledger refuses to pay a payer for its own
        // envelope, so the settle fails even with a technically valid receipt.
        assert!(
            crate::Pallet::<Test>::settle_batch(&PAYER, epoch, batch(alloc::vec![item])).is_err()
        );
    });
}

#[test]
fn a_settled_receipt_can_be_proven_inside_its_batch() {
    new_test_ext(&[PAYER, RELAY]).execute_with(|| {
        uncapped();
        assert_ok!(crate::Pallet::<Test>::add_relay_bond(&RELAY, 1));
        escrow_for(1, 1_024);
        let epoch = Pallet::<Test>::epoch_now();
        let recipient = recipient_pair();
        escrow_for(2, 512);
        let first = receipt(envelope(1), 1_024, epoch, &recipient);
        let second = receipt(envelope(2), 512, epoch, &recipient);
        let leaves = [
            verifier::relay_digest(&first),
            verifier::relay_digest(&second),
        ];
        assert_ok!(crate::Pallet::<Test>::settle_batch(
            &RELAY,
            epoch,
            batch(alloc::vec![first.clone(), second.clone()])
        ));
        let path = sibling_path(&leaves, 0).expect("in range");
        let path = BoundedVec::try_from(path).expect("path fits");
        assert_ok!(crate::Pallet::<Test>::prove_inclusion(
            &RELAY, epoch, 0, &first, 0, &path
        ));
        assert_noop!(
            crate::Pallet::<Test>::prove_inclusion(&RELAY, epoch, 0, &first, 1, &path),
            Error::<Test>::ReceiptNotInBatch
        );
    });
}

#[test]
fn an_empty_batch_is_refused() {
    new_test_ext(&[RELAY]).execute_with(|| {
        assert_ok!(crate::Pallet::<Test>::add_relay_bond(&RELAY, 1));
        let epoch = Pallet::<Test>::epoch_now();
        assert_noop!(
            crate::Pallet::<Test>::settle_batch(&RELAY, epoch, batch(alloc::vec![])),
            Error::<Test>::EmptyBatch
        );
    });
}

#[test]
fn a_receipt_copied_from_another_relay_is_refused() {
    new_test_ext(&[PAYER, RELAY, 3]).execute_with(|| {
        uncapped();
        assert_ok!(crate::Pallet::<Test>::add_relay_bond(&RELAY, 1));
        assert_ok!(crate::Pallet::<Test>::add_relay_bond(&3, 1));
        escrow_for(1, 1_024);
        let epoch = Pallet::<Test>::epoch_now();
        let item = receipt(envelope(1), 1_024, epoch, &recipient_pair());
        // Relay 3 copies the receipt, but the signed relay key belongs to relay 2.
        assert_noop!(
            crate::Pallet::<Test>::settle_batch(&3, epoch, batch(alloc::vec![item])),
            Error::<Test>::RelayKeyMismatch
        );
    });
}

#[test]
fn a_batch_that_repeats_a_receipt_is_refused() {
    new_test_ext(&[PAYER, RELAY]).execute_with(|| {
        uncapped();
        assert_ok!(crate::Pallet::<Test>::add_relay_bond(&RELAY, 1));
        escrow_for(1, 1_024);
        let epoch = Pallet::<Test>::epoch_now();
        let item = receipt(envelope(1), 1_024, epoch, &recipient_pair());
        assert_noop!(
            crate::Pallet::<Test>::settle_batch(
                &RELAY,
                epoch,
                batch(alloc::vec![item.clone(), item])
            ),
            Error::<Test>::DuplicateReceipt
        );
    });
}

#[test]
fn custody_is_paid_only_against_the_recipients_fetch_receipt() {
    new_test_ext(&[PAYER, RELAY]).execute_with(|| {
        assert_ok!(crate::mock::Ledger::send_message(
            RuntimeOrigin::signed(PAYER),
            envelope(3),
            commitment(),
            1_024,
            0,
            1,
        ));
        let epoch = Pallet::<Test>::epoch_now();
        let recipient = recipient_pair();
        let mut claim = crate::RetrievalReceipt {
            envelope: envelope(3),
            bytes: 1_024,
            epoch,
            days: 1,
            custodian: RELAY,
            recipient_key: recipient.public().0,
            signature: [0u8; 64],
        };
        claim.signature = *recipient.sign(&verifier::retrieval_digest(&claim)).as_ref();
        let before = crate::mock::Balances::free_balance(RELAY);
        assert_ok!(crate::Pallet::<Test>::verify_custody_claim(&RELAY, &claim));
        assert!(crate::mock::Balances::free_balance(RELAY) > before);
    });
}

#[test]
fn a_forged_custody_receipt_pays_nothing() {
    new_test_ext(&[PAYER, RELAY]).execute_with(|| {
        assert_ok!(crate::mock::Ledger::send_message(
            RuntimeOrigin::signed(PAYER),
            envelope(4),
            commitment(),
            1_024,
            0,
            1,
        ));
        let epoch = Pallet::<Test>::epoch_now();
        let mut claim = crate::RetrievalReceipt {
            envelope: envelope(4),
            bytes: 1_024,
            epoch,
            days: 1,
            custodian: RELAY,
            recipient_key: recipient_pair().public().0,
            signature: [0u8; 64],
        };
        claim.signature = *ed25519::Pair::from_seed(&[8u8; 32])
            .sign(&verifier::retrieval_digest(&claim))
            .as_ref();
        assert_noop!(
            crate::Pallet::<Test>::verify_custody_claim(&RELAY, &claim),
            Error::<Test>::ReceiptSignatureInvalid
        );
    });
}

#[test]
fn a_custody_receipt_is_paid_once_however_often_it_is_submitted() {
    new_test_ext(&[PAYER, RELAY]).execute_with(|| {
        assert_ok!(crate::mock::Ledger::send_message(
            RuntimeOrigin::signed(PAYER),
            envelope(5),
            commitment(),
            1_024,
            0,
            1,
        ));
        let epoch = Pallet::<Test>::epoch_now();
        let recipient = recipient_pair();
        let mut claim = crate::RetrievalReceipt {
            envelope: envelope(5),
            bytes: 1_024,
            epoch,
            days: 1,
            custodian: RELAY,
            recipient_key: recipient.public().0,
            signature: [0u8; 64],
        };
        claim.signature = *recipient.sign(&verifier::retrieval_digest(&claim)).as_ref();
        assert_ok!(crate::Pallet::<Test>::verify_custody_claim(&RELAY, &claim));
        // The receipt is public once it is in a transaction, so a copy must not drain the budget.
        assert_noop!(
            crate::Pallet::<Test>::verify_custody_claim(&RELAY, &claim),
            Error::<Test>::ReceiptAlreadyUsed
        );
    });
}

#[test]
fn only_the_named_custodian_can_claim_a_retrieval_receipt() {
    new_test_ext(&[PAYER, RELAY, PROVIDER]).execute_with(|| {
        assert_ok!(crate::mock::Ledger::send_message(
            RuntimeOrigin::signed(PAYER),
            envelope(6),
            commitment(),
            1_024,
            0,
            1,
        ));
        let epoch = Pallet::<Test>::epoch_now();
        let recipient = recipient_pair();
        let mut claim = crate::RetrievalReceipt {
            envelope: envelope(6),
            bytes: 1_024,
            epoch,
            days: 1,
            custodian: RELAY,
            recipient_key: recipient.public().0,
            signature: [0u8; 64],
        };
        claim.signature = *recipient.sign(&verifier::retrieval_digest(&claim)).as_ref();
        assert_noop!(
            crate::Pallet::<Test>::verify_custody_claim(&PROVIDER, &claim),
            Error::<Test>::NotTheCustodian
        );
    });
}

#[test]
fn relay_weight_counts_only_bytes_that_were_paid_for() {
    new_test_ext(&[PAYER, RELAY]).execute_with(|| {
        uncapped();
        assert_ok!(crate::Pallet::<Test>::add_relay_bond(&RELAY, 1));
        escrow_for(7, 4_096);
        let epoch = Pallet::<Test>::epoch_now();
        let item = receipt(envelope(7), 4_096, epoch, &recipient_pair());
        let leaf = verifier::relay_digest(&item);
        assert_ok!(crate::Pallet::<Test>::settle_batch(
            &RELAY,
            epoch,
            batch(alloc::vec![item.clone()])
        ));
        assert_eq!(crate::RelayBytes::<Test>::get((epoch, RELAY)), 4_096);
        // A second submission of the same receipt pays nothing new, so it must not add weight either.
        assert!(
            crate::Pallet::<Test>::settle_batch(&RELAY, epoch, batch(alloc::vec![item])).is_err()
        );
        assert_eq!(crate::RelayBytes::<Test>::get((epoch, RELAY)), 4_096);
        assert!(UsedReceipts::<Test>::contains_key(leaf));
    });
}

#[test]
fn a_receipt_claiming_more_than_its_envelope_is_dropped_without_sinking_the_batch() {
    new_test_ext(&[PAYER, RELAY]).execute_with(|| {
        uncapped();
        assert_ok!(crate::Pallet::<Test>::add_relay_bond(&RELAY, 1));
        escrow_for(11, 1_024);
        let epoch = Pallet::<Test>::epoch_now();
        let recipient = recipient_pair();
        let good = receipt(envelope(11), 1_024, epoch, &recipient);
        let forged = receipt(envelope(11), 1_048_576, epoch, &recipient);
        let before = crate::mock::Balances::free_balance(RELAY);
        // The forged receipt is dropped on its own; the honest one still settles.
        assert_ok!(crate::Pallet::<Test>::settle_batch(
            &RELAY,
            epoch,
            batch(alloc::vec![forged, good])
        ));
        assert!(crate::mock::Balances::free_balance(RELAY) > before);
        // Only the honest receipt's bytes were credited.
        assert_eq!(crate::RelayBytes::<Test>::get((epoch, RELAY)), 1_024);
    });
}

#[test]
fn a_receipt_with_no_escrow_does_not_sink_the_rest_of_the_batch() {
    new_test_ext(&[PAYER, RELAY]).execute_with(|| {
        uncapped();
        assert_ok!(crate::Pallet::<Test>::add_relay_bond(&RELAY, 1));
        escrow_for(12, 1_024);
        let epoch = Pallet::<Test>::epoch_now();
        let recipient = recipient_pair();
        // Envelope 13 was never charged, so its receipt has nothing to settle against. One dead
        // receipt must not cost the relay the honest one beside it.
        let dead = receipt(envelope(13), 1_024, epoch, &recipient);
        let live = receipt(envelope(12), 1_024, epoch, &recipient);
        let before = crate::mock::Balances::free_balance(RELAY);
        assert_ok!(crate::Pallet::<Test>::settle_batch(
            &RELAY,
            epoch,
            batch(alloc::vec![dead, live])
        ));
        assert!(crate::mock::Balances::free_balance(RELAY) > before);
    });
}
