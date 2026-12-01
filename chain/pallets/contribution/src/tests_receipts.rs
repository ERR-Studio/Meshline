//! Relay settlement: signatures, the 72-hour window, replay, and inclusion proofs.

use frame_support::{assert_noop, assert_ok, BoundedVec};
use meshline_chain_primitives::{merkle_root, sibling_path, Hash};
use sp_core::{ed25519, Pair};

use crate::{mock::*, types::RelayReceipt, verifier, Error, Pallet, ReceiptBatches, UsedReceipts};

const RELAY: u64 = 2;
const PAYER: u64 = 1;

fn envelope(seed: u8) -> Hash {
    [seed; 32]
}

fn receipt(envelope_id: Hash, bytes: u64, epoch: u32, recipient: &ed25519::Pair) -> RelayReceipt {
    let mut receipt = RelayReceipt {
        envelope: envelope_id,
        relay_epoch_key: [3u8; 32],
        bytes,
        epoch,
        recipient_key: recipient.public().0,
        signature: [0u8; 64],
    };
    receipt.signature = *recipient.sign(&verifier::relay_digest(&receipt)).as_ref();
    receipt
}

/// Open a message escrow that pays for one hop of `bytes` on envelope `seed`.
fn escrow_for(seed: u8, bytes: u32) {
    assert_ok!(crate::mock::Ledger::send_message(
        RuntimeOrigin::signed(PAYER),
        envelope(seed),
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
        assert_ok!(crate::Pallet::<Test>::add_relay_bond(&RELAY, 1));
        escrow_for(1, 1_024);
        let epoch = Pallet::<Test>::epoch_now();
        let recipient = ed25519::Pair::from_seed(&[7u8; 32]);
        let item = receipt(envelope(1), 1_024, epoch, &recipient);
        let before = crate::mock::Balances::free_balance(RELAY);
        assert_ok!(crate::Pallet::<Test>::settle_batch(
            &RELAY,
            epoch,
            batch(alloc::vec![item.clone()])
        ));
        assert!(crate::mock::Balances::free_balance(RELAY) > before);
        let record = ReceiptBatches::<Test>::get((epoch, RELAY)).expect("batch stored");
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
        let honest = ed25519::Pair::from_seed(&[7u8; 32]);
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
        assert_ok!(crate::Pallet::<Test>::add_relay_bond(&RELAY, 1));
        escrow_for(1, 1_024);
        let epoch = Pallet::<Test>::epoch_now();
        let recipient = ed25519::Pair::from_seed(&[7u8; 32]);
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
        let recipient = ed25519::Pair::from_seed(&[7u8; 32]);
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
        let recipient = ed25519::Pair::from_seed(&[7u8; 32]);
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
        let recipient = ed25519::Pair::from_seed(&[7u8; 32]);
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
        assert_ok!(crate::Pallet::<Test>::add_relay_bond(&RELAY, 1));
        escrow_for(1, 1_024);
        let epoch = Pallet::<Test>::epoch_now();
        let recipient = ed25519::Pair::from_seed(&[7u8; 32]);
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
            &RELAY, epoch, &first, 0, &path
        ));
        assert_noop!(
            crate::Pallet::<Test>::prove_inclusion(&RELAY, epoch, &first, 1, &path),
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
