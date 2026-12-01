// SPDX-License-Identifier: GPL-3.0-or-later
//! The seam the contribution pallet pays through.
//!
//! Payouts are not public extrinsics: a relay cannot drain an escrow itself, it can only ask the
//! contribution pallet to settle receipts that the chain has verified. That pallet calls the trait
//! below, which is the only way money leaves an escrow.

use frame_support::{ensure, pallet_prelude::DispatchError};
use meshline_chain_primitives::{receipt, Hash};

use crate::{
    types::EnvelopeId, Economy, Error, Event, Messages, Pallet, PayerAccrual, RelayAccrual, Rents,
    Settlement,
};

use meshline_chain_primitives::{EconomyConfig, EconomyProvider};

/// The ledger is the single owner of the price list; this is how other pallets read it.
impl<T: crate::Config> EconomyProvider for Pallet<T> {
    fn economy() -> EconomyConfig {
        Economy::<T>::get()
    }
}

/// How a verified contribution turns into money.
pub trait EscrowSettlement<AccountId> {
    /// Pay `provider` for forwarding `bytes` of `envelope` during `epoch`, up to `max_pay` nano.
    ///
    /// `max_pay` is what the receipt is still owed: a receipt whose earlier claim the cap partly
    /// withheld may only be topped up to its own fee, never paid that fee a second time.
    ///
    /// Returns what was paid and what the single-source cap withheld.
    ///
    /// # Errors
    ///
    /// Fails when the escrow is unknown, closed, being claimed by its own payer, or when the receipt
    /// is outside the 72-hour window of ADR-0002 §5.
    fn settle_relay(
        envelope: &EnvelopeId,
        provider: &AccountId,
        recipient_key: &[u8; 32],
        bytes: u64,
        max_pay: u128,
        epoch: u32,
    ) -> Result<Settlement, DispatchError>;

    /// Pay `provider` `days` of custody for a held envelope.
    ///
    /// # Errors
    ///
    /// Fails when the escrow is unknown, closed, or the provider is the payer.
    fn settle_custody(
        envelope: &EnvelopeId,
        provider: &AccountId,
        recipient_key: &[u8; 32],
        days: u32,
    ) -> Result<Settlement, DispatchError>;

    /// Ciphertext bytes the escrow for `envelope` was funded for, if it exists.
    ///
    /// A receipt claiming more than this is either forged or written against a payer that
    /// under-declared the length, so a batch can drop it without asking for a settlement that must
    /// fail.
    fn funded_bytes(envelope: &EnvelopeId) -> Option<u64>;

    /// Pay `provider` one verified day of rent for `shard_root`.
    ///
    /// # Errors
    ///
    /// Fails when no rent was pre-paid for that shard set or the committed days are used up.
    fn settle_storage(shard_root: &Hash, provider: &AccountId) -> Result<u128, DispatchError>;
}

impl<T: crate::Config> EscrowSettlement<T::AccountId> for Pallet<T> {
    fn settle_relay(
        envelope: &EnvelopeId,
        provider: &T::AccountId,
        recipient_key: &[u8; 32],
        bytes: u64,
        max_pay: u128,
        epoch: u32,
    ) -> Result<Settlement, DispatchError> {
        let economy = Economy::<T>::get();
        ensure!(
            receipt::within_window(&economy, epoch, Self::epoch()),
            Error::<T>::ReceiptOutOfWindow
        );
        ensure!(
            !receipt::is_void(&economy, epoch, Self::epoch()),
            Error::<T>::ReceiptVoid
        );
        let mut escrow = Messages::<T>::get(envelope).ok_or(Error::<T>::UnknownEnvelope)?;
        ensure!(!escrow.closed, Error::<T>::EscrowClosed);
        ensure!(escrow.payer != *provider, Error::<T>::SelfPayment);
        // A receipt cannot vouch for more ciphertext than the payer funded: without this the claimed
        // bytes are an unbound number, and anything weighted by them (the reward pool) is farmable.
        ensure!(bytes <= escrow.bytes, Error::<T>::BytesExceedEnvelope);
        ensure!(
            receipt::recipient_commitment(recipient_key) == escrow.recipient,
            Error::<T>::RecipientMismatch
        );
        let due = economy
            .relay_fee(bytes)
            .min(escrow.relay_budget)
            .min(max_pay);
        ensure!(due > 0, Error::<T>::NothingToPay);
        let (paid, withheld) = Self::cap_single_source(epoch, provider, &escrow.payer, due);
        if paid > 0 {
            // Pay before recording: a caller that swallows a settlement error must not leave the
            // single-source accrual charged for money that never moved.
            Self::transfer_between(&Self::escrow_account(), provider, paid)?;
            Self::record_single_source(epoch, provider, &escrow.payer, paid);
            escrow.relay_budget -= paid;
            escrow.closed = escrow.is_spent();
            Messages::<T>::insert(envelope, &escrow);
        }
        Self::deposit_event(Event::RelayPaid {
            provider: provider.clone(),
            paid,
            withheld,
            epoch,
        });
        Ok(Settlement { paid, withheld })
    }

    fn settle_custody(
        envelope: &EnvelopeId,
        provider: &T::AccountId,
        recipient_key: &[u8; 32],
        days: u32,
    ) -> Result<Settlement, DispatchError> {
        let economy = Economy::<T>::get();
        let mut escrow = Messages::<T>::get(envelope).ok_or(Error::<T>::UnknownEnvelope)?;
        ensure!(!escrow.closed, Error::<T>::EscrowClosed);
        ensure!(escrow.payer != *provider, Error::<T>::SelfPayment);
        ensure!(
            receipt::recipient_commitment(recipient_key) == escrow.recipient,
            Error::<T>::RecipientMismatch
        );
        let due = economy.custody_fee(days).min(escrow.custody_budget);
        ensure!(due > 0, Error::<T>::NothingToPay);
        Self::transfer_between(&Self::escrow_account(), provider, due)?;
        escrow.custody_budget -= due;
        escrow.closed = escrow.is_spent();
        Messages::<T>::insert(envelope, &escrow);
        Self::deposit_event(Event::CustodyPaid {
            provider: provider.clone(),
            paid: due,
        });
        Ok(Settlement {
            paid: due,
            withheld: 0,
        })
    }

    fn funded_bytes(envelope: &EnvelopeId) -> Option<u64> {
        Messages::<T>::get(envelope).map(|escrow| escrow.bytes)
    }

    fn settle_storage(shard_root: &Hash, provider: &T::AccountId) -> Result<u128, DispatchError> {
        let mut rent = Rents::<T>::get(shard_root).ok_or(Error::<T>::UnknownShardSet)?;
        ensure!(!rent.is_exhausted(), Error::<T>::NothingToPay);
        ensure!(rent.writer != *provider, Error::<T>::SelfPayment);
        let due = rent.per_day();
        ensure!(due > 0, Error::<T>::EmptyRental);
        Self::transfer_between(&Self::escrow_account(), provider, due)?;
        rent.claimed += due;
        rent.days_claimed += 1;
        Rents::<T>::insert(shard_root, &rent);
        Self::deposit_event(Event::StorageRentPaid {
            provider: provider.clone(),
            shard_root: *shard_root,
            paid: due,
        });
        Ok(due)
    }
}

impl<T: crate::Config> Pallet<T> {
    /// Enforce ADR-0002 §4 rule 2: one payer may fund at most `single_source_share_bp` of a relay's
    /// epoch income.
    ///
    /// The bound is on the *post-payment* total, `payer_so_far + p <= share * (relay_total + p)`, so
    /// the invariant holds for the income that actually accrues. Solved for `p`:
    /// `p <= (share * relay_total - payer_so_far) / (1 - share)`.
    ///
    /// Below `relay_cap_floor` the rule is not applied, because a relay with one customer could
    /// otherwise never earn and its carry could never clear. What the cap withholds stays on the
    /// receipt's claim record and in the escrow, so it can be claimed later or refunded to the
    /// sender; nobody's funds are lost.
    fn cap_single_source(
        epoch: u32,
        provider: &T::AccountId,
        payer: &T::AccountId,
        due: u128,
    ) -> (u128, u128) {
        let economy = Economy::<T>::get();
        let share_bp = u128::from(economy.single_source_share_bp);
        let relay_total = RelayAccrual::<T>::get((epoch, provider.clone()));
        let payer_so_far = PayerAccrual::<T>::get((epoch, provider.clone(), payer.clone()));
        let paid = if share_bp >= 10_000 || relay_total < economy.relay_cap_floor {
            due
        } else {
            let headroom = (relay_total * share_bp / 10_000).saturating_sub(payer_so_far);
            due.min(headroom * 10_000 / (10_000 - share_bp))
        };
        (paid, due - paid)
    }

    /// Charge `paid` against the relay's epoch income and the payer's share of it.
    fn record_single_source(epoch: u32, provider: &T::AccountId, payer: &T::AccountId, paid: u128) {
        let relay_total = RelayAccrual::<T>::get((epoch, provider.clone()));
        let payer_so_far = PayerAccrual::<T>::get((epoch, provider.clone(), payer.clone()));
        RelayAccrual::<T>::insert((epoch, provider.clone()), relay_total.saturating_add(paid));
        PayerAccrual::<T>::insert(
            (epoch, provider.clone(), payer.clone()),
            payer_so_far.saturating_add(paid),
        );
    }
}
