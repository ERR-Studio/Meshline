// SPDX-License-Identifier: GPL-3.0-or-later
//! Relay settlement: recipient-signed receipts, aggregated under a Merkle root (ADR-0007 §3).
//!
//! A receipt is valid only if the recipient the payer committed to signed it, the relay key inside
//! it belongs to the submitting account, it has not been settled in full before, and it is inside the
//! window. Payment then comes out of the sender's escrow, so a relay can never pay itself
//! (`C-INC-5`).

use codec::Encode;
use frame_support::{ensure, pallet_prelude::DispatchResult};
use meshline_chain_primitives::{merkle_root, receipt as receipt_math, verify_path, Hash};
use pallet_meshline_ledger::settlement::EscrowSettlement;

use crate::{
    types::{Path, ReceiptBatchRecord, RelayReceipt},
    verifier, BatchCount, CustodyClaims, Error, Event, Pallet, ReceiptBatches, ReceiptClaims,
    UsedReceipts,
};

impl<T: crate::Config> Pallet<T> {
    /// Verify and settle a batch of receipts.
    pub(crate) fn settle_batch(
        relay: &T::AccountId,
        epoch: u32,
        receipts: crate::pallet::ReceiptsOf,
    ) -> DispatchResult {
        ensure!(!receipts.is_empty(), Error::<T>::EmptyBatch);
        Self::ensure_relay_capacity(relay)?;
        let economy = Self::economy();
        let now = Self::epoch_now();
        ensure!(epoch <= now, Error::<T>::ReceiptFromTheFuture);
        ensure!(
            receipt_math::within_window(&economy, epoch, now),
            Error::<T>::ReceiptWindowClosed
        );
        let expected_key = receipt_math::relay_epoch_key(&relay.encode(), epoch);
        let mut leaves: alloc::vec::Vec<Hash> = alloc::vec::Vec::with_capacity(receipts.len());
        let mut bytes = 0u64;
        for item in receipts.iter() {
            ensure!(item.epoch == epoch, Error::<T>::ReceiptWindowClosed);
            ensure!(
                item.relay_epoch_key == expected_key,
                Error::<T>::RelayKeyMismatch
            );
            ensure!(
                verifier::verify_relay_receipt(item),
                Error::<T>::ReceiptSignatureInvalid
            );
            let leaf = verifier::relay_digest(item);
            // A batch that repeats a receipt would otherwise be paid twice for one delivery.
            ensure!(!leaves.contains(&leaf), Error::<T>::DuplicateReceipt);
            leaves.push(leaf);
            bytes = bytes.saturating_add(item.bytes);
        }
        let root = merkle_root(&leaves);
        let mut paid = 0u128;
        let mut reward_bytes = 0u64;
        let mut first_error: Option<sp_runtime::DispatchError> = None;
        for item in receipts.iter() {
            let leaf = verifier::relay_digest(item);
            let due = economy.relay_fee(item.bytes);
            let already = ReceiptClaims::<T>::get(leaf);
            ensure!(already < due, Error::<T>::ReceiptAlreadyUsed);
            // Only what this receipt is still owed: the cap may have withheld part of it before,
            // and paying the full fee again would take it out of another relay's budget.
            // A receipt claiming more than its escrow funded is dropped on its own: aborting the
            // loop would hand any payer a way to poison honest receipts for its own envelopes.
            if <T::Ledger as EscrowSettlement<T::AccountId>>::funded_bytes(&item.envelope)
                .is_some_and(|funded| item.bytes > funded)
            {
                continue;
            }
            // Any settlement failure is that receipt's problem — a refunded, spent or self-paid
            // escrow — and must not cost the relay the rest of its honest receipts. If nothing at all
            // settled the batch still reports the first failure instead of pretending it worked.
            let settled = match <T::Ledger as EscrowSettlement<T::AccountId>>::settle_relay(
                &item.envelope,
                relay,
                &item.recipient_key,
                item.bytes,
                due - already,
                epoch,
            ) {
                Ok(settled) => settled,
                Err(error) => {
                    first_error.get_or_insert(error);
                    continue;
                }
            };
            let claimed = already.saturating_add(settled.paid).min(due);
            ReceiptClaims::<T>::insert(leaf, claimed);
            if claimed >= due {
                UsedReceipts::<T>::insert(leaf, ());
            }
            // Reward weight follows the share of the fee actually paid. The sum over later payments
            // is already bounded by the receipt's own bytes, because a settlement can never pay past
            // its fee, so a remainder top-up correctly credits its own share.
            if settled.paid > 0 {
                let credited =
                    u64::try_from(u128::from(item.bytes).saturating_mul(settled.paid) / due.max(1))
                        .unwrap_or(item.bytes);
                reward_bytes = reward_bytes.saturating_add(credited);
            }
            paid = paid.saturating_add(settled.paid);
            if settled.withheld > 0 {
                Self::deposit_event(Event::ReceiptWithheld {
                    relay: relay.clone(),
                    withheld: settled.withheld,
                    epoch,
                });
            }
        }
        if let Some(error) = first_error {
            if paid == 0 {
                return Err(error);
            }
        }
        crate::RelayBytes::<T>::mutate((epoch, relay.clone()), |settled| {
            *settled = settled.saturating_add(reward_bytes);
        });
        let batch = BatchCount::<T>::get((epoch, relay.clone()));
        BatchCount::<T>::insert((epoch, relay.clone()), batch.saturating_add(1));
        ReceiptBatches::<T>::insert(
            (epoch, relay.clone(), batch),
            ReceiptBatchRecord {
                root,
                count: receipts.len() as u32,
                bytes,
            },
        );
        Self::deposit_event(Event::ReceiptBatchSettled {
            relay: relay.clone(),
            epoch,
            batch,
            root,
            count: receipts.len() as u32,
            bytes,
            paid,
        });
        Ok(())
    }

    /// Show that a receipt is inside a settled batch.
    pub(crate) fn prove_inclusion(
        relay: &T::AccountId,
        epoch: u32,
        batch: u32,
        receipt: &RelayReceipt,
        leaf_index: u32,
        path: &Path,
    ) -> DispatchResult {
        let record = ReceiptBatches::<T>::get((epoch, relay.clone(), batch))
            .ok_or(Error::<T>::ReceiptNotInBatch)?;
        let leaf = verifier::relay_digest(receipt);
        ensure!(
            verify_path(
                &record.root,
                u64::from(record.count),
                u64::from(leaf_index),
                &leaf,
                path
            ),
            Error::<T>::ReceiptNotInBatch
        );
        Self::deposit_event(Event::ReceiptProven {
            relay: relay.clone(),
            epoch,
        });
        Ok(())
    }

    /// Verify a custody retrieval receipt and release the sender's custody budget against it.
    pub(crate) fn verify_custody_claim(
        provider: &T::AccountId,
        receipt: &crate::types::RetrievalReceipt<T::AccountId>,
    ) -> DispatchResult {
        ensure!(
            verifier::verify_retrieval_receipt(receipt),
            Error::<T>::ReceiptSignatureInvalid
        );
        ensure!(receipt.custodian == *provider, Error::<T>::NotTheCustodian);
        let now = Self::epoch_now();
        ensure!(receipt.epoch <= now, Error::<T>::ReceiptFromTheFuture);
        ensure!(
            receipt_math::within_window(&Self::economy(), receipt.epoch, now),
            Error::<T>::ReceiptWindowClosed
        );
        // One payout per receipt, however often it is submitted. The digest covers the envelope,
        // the attested days and the custodian, so a copy cannot be replayed or redirected.
        let digest = verifier::retrieval_digest(receipt);
        ensure!(
            !CustodyClaims::<T>::contains_key(digest),
            Error::<T>::ReceiptAlreadyUsed
        );
        CustodyClaims::<T>::insert(digest, ());
        let _ = <T::Ledger as EscrowSettlement<T::AccountId>>::settle_custody(
            &receipt.envelope,
            provider,
            &receipt.recipient_key,
            receipt.days,
        )?;
        Ok(())
    }
}
