// SPDX-License-Identifier: GPL-3.0-or-later
//! Bodies of the ledger extrinsics.
//!
//! Kept out of the pallet macro so the macro-heavy declaration file stays readable, and so the
//! charging rules can be unit-tested through `Pallet::` methods without a signed origin.

use frame_support::{ensure, pallet_prelude::DispatchResult, traits::Get};
use meshline_chain_primitives::Hash;

use crate::{
    types::EnvelopeId, Economy, Error, Escrow, Event, Messages, Pallet, Rents, StorageRent,
    Tombstone, TombstoneCount, Tombstones,
};

impl<T: crate::Config> Pallet<T> {
    /// Charge the sender and open the escrow for one envelope.
    pub(crate) fn charge_message(
        payer: &T::AccountId,
        envelope: EnvelopeId,
        recipient: Hash,
        ciphertext_len: u32,
        hops_max: u8,
        custody_days_max: u32,
    ) -> DispatchResult {
        let economy = Economy::<T>::get();
        ensure!(
            !Messages::<T>::contains_key(envelope),
            Error::<T>::EnvelopeExists
        );
        let bytes = u64::from(ciphertext_len);
        let fee = economy.message_fee(ciphertext_len);
        let relay_budget = economy.relay_fee(bytes) * u128::from(hops_max);
        let custody_budget = economy.custody_fee(custody_days_max);
        // The fee comes out of the identity's activation quota while it has one, and that Coin goes
        // straight from the pool to the fee sink: the holder never sees it as a balance.
        let from_quota = Self::spend_quota(payer, fee, &T::FeeSink::get());
        Self::transfer_between(payer, &T::FeeSink::get(), fee - from_quota)?;
        // The floor sits *on top of* the budgets, not inside them: it keeps the escrow account alive
        // for a message whose budgets are below the existential deposit, and it makes sure a full
        // payout cannot leave the account as dust that the currency then burns. It is refundable.
        let floor = economy.min_escrow;
        let escrowed = relay_budget + custody_budget + floor;
        Self::transfer_between(payer, &Self::escrow_account(), escrowed)?;
        Messages::<T>::insert(
            envelope,
            Escrow {
                payer: payer.clone(),
                recipient,
                bytes,
                hops_max,
                opened_at: Self::now_secs(),
                relay_budget,
                custody_budget,
                floor,
                closed: escrowed == 0u128,
            },
        );
        Self::deposit_event(Event::MessageCharged {
            payer: payer.clone(),
            envelope,
            fee,
            bytes,
            escrowed,
        });
        Ok(())
    }

    /// Charge a writer for storing one shard set for `days` days.
    pub(crate) fn charge_storage(
        payer: &T::AccountId,
        shard_root: Hash,
        bytes: u64,
        days: u32,
    ) -> DispatchResult {
        ensure!(days > 0, Error::<T>::EmptyRental);
        ensure!(
            !Rents::<T>::contains_key(shard_root),
            Error::<T>::RentalExists
        );
        let rent = Economy::<T>::get().storage_rent(bytes, days);
        ensure!(rent > 0, Error::<T>::EmptyRental);
        // Storage rent is the other thing a quota may pay for (ADR-0002 §4 rule 4).
        let from_quota = Self::spend_quota(payer, rent, &Self::escrow_account());
        Self::transfer_between(payer, &Self::escrow_account(), rent - from_quota)?;
        Rents::<T>::insert(
            shard_root,
            StorageRent {
                writer: payer.clone(),
                deposited: rent,
                claimed: 0,
                days,
                days_claimed: 0,
            },
        );
        Self::deposit_event(Event::StorageCharged {
            payer: payer.clone(),
            shard_root,
            rent,
        });
        Ok(())
    }

    /// Record the on-chain trace of a local soft delete.
    ///
    /// `_who` is authenticated by the signed origin; it is deliberately not stored, so the trace
    /// says "this content was hidden in this epoch" and nothing about who hid it from whom.
    pub(crate) fn trace_deletion(_who: &T::AccountId, content_hash: Hash) -> DispatchResult {
        ensure!(
            !Tombstones::<T>::contains_key(content_hash),
            Error::<T>::TombstoneExists
        );
        let seq = TombstoneCount::<T>::get();
        let epoch = Self::epoch();
        Tombstones::<T>::insert(content_hash, Tombstone { seq, epoch });
        TombstoneCount::<T>::put(seq + 1);
        Self::deposit_event(Event::Tombstoned {
            content_hash,
            epoch,
        });
        Ok(())
    }

    /// Return an expired escrow's remainder to its payer.
    pub(crate) fn settle_refund(envelope: &EnvelopeId) -> DispatchResult {
        let mut escrow = Messages::<T>::get(envelope).ok_or(Error::<T>::UnknownEnvelope)?;
        ensure!(!escrow.closed, Error::<T>::EscrowClosed);
        let economy = Economy::<T>::get();
        ensure!(
            Self::now_secs() >= escrow.opened_at.saturating_add(economy.escrow_ttl_secs),
            Error::<T>::NotExpired
        );
        let amount = escrow.relay_budget + escrow.custody_budget + escrow.floor;
        escrow.relay_budget = 0;
        escrow.custody_budget = 0;
        escrow.floor = 0;
        escrow.closed = true;
        Messages::<T>::insert(envelope, &escrow);
        Self::transfer_between(&Self::escrow_account(), &escrow.payer, amount)?;
        Self::deposit_event(Event::EscrowRefunded {
            payer: escrow.payer,
            amount,
        });
        Ok(())
    }
}
