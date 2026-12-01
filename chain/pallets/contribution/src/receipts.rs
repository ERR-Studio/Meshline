//! Relay settlement: recipient-signed receipts, aggregated under a Merkle root (ADR-0007 §3).
//!
//! Nothing in this path can invent a delivery. A receipt is valid only if the recipient signed it,
//! it has not been settled before, and it is inside the 72-hour window; the payment then comes out
//! of the sender's escrow, so a relay can never pay itself (`C-INC-5`).

use frame_support::{ensure, pallet_prelude::DispatchResult};
use meshline_chain_primitives::{merkle_root, receipt as receipt_math, verify_path, Hash};

use crate::{
    types::{Path, ReceiptBatchRecord, RelayReceipt},
    verifier, Error, Event, Pallet, ReceiptBatches, UsedReceipts,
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
        let mut leaves: alloc::vec::Vec<Hash> = alloc::vec::Vec::with_capacity(receipts.len());
        let mut bytes = 0u64;
        for item in receipts.iter() {
            ensure!(item.epoch == epoch, Error::<T>::ReceiptWindowClosed);
            ensure!(
                verifier::verify_relay_receipt(item),
                Error::<T>::ReceiptSignatureInvalid
            );
            let leaf = verifier::relay_digest(item);
            ensure!(
                !UsedReceipts::<T>::contains_key(leaf),
                Error::<T>::ReceiptAlreadyUsed
            );
            leaves.push(leaf);
            bytes = bytes.saturating_add(item.bytes);
        }
        let root = merkle_root(&leaves);
        let mut paid = 0u128;
        for item in receipts.iter() {
            let settled = <T::Ledger as pallet_meshline_ledger::settlement::EscrowSettlement<
                T::AccountId,
            >>::settle_relay(&item.envelope, relay, item.bytes, epoch)?;
            paid = paid.saturating_add(settled.paid);
        }
        for leaf in &leaves {
            UsedReceipts::<T>::insert(leaf, ());
        }
        ReceiptBatches::<T>::insert(
            (epoch, relay.clone()),
            ReceiptBatchRecord {
                root,
                count: receipts.len() as u32,
                bytes,
            },
        );
        Self::deposit_event(Event::ReceiptBatchSettled {
            relay: relay.clone(),
            epoch,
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
        receipt: &RelayReceipt,
        leaf_index: u32,
        path: &Path,
    ) -> DispatchResult {
        let batch = ReceiptBatches::<T>::get((epoch, relay.clone()))
            .ok_or(Error::<T>::ReceiptNotInBatch)?;
        let leaf = verifier::relay_digest(receipt);
        ensure!(
            verify_path(
                &batch.root,
                u64::from(batch.count),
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
}
