//! Paying the contribution pool out by verified capacity (ADR-0003 §2).
//!
//! The share is anchored to capacity that the chain has actually verified, not to bytes forwarded,
//! not to fees received, and not to the number of identities: traffic- and fee-proportional shares
//! are farmable by sending to yourself, and equal shares are farmable by splitting one stake into
//! many tiny identities. Capacity costs the attacker the disk or the circuits it claims, and a PDP
//! challenge can take it away again.
//!
//! Per epoch: `min(capacity_i, median_multiple * median)` weights the operator pot, each operator is
//! capped at `operator_cap_bp` of it, and whatever is left over is carried for a few epochs before it
//! folds into the next tier's emission rather than being destroyed.

use frame_support::{
    traits::{
        fungible::{Inspect, Mutate},
        Get,
    },
    weights::Weight,
};
use meshline_chain_primitives::{epoch_emission, EmissionConfig};

use crate::{
    types::Bond, Bonds, Emission, EmissionCarry, Emitted, InServiceAt, LastProof, Pallet,
    Providers, Revoked,
};

/// One operator's verified capacity and what it earned this epoch.
struct Share<AccountId> {
    who: AccountId,
    capacity: u128,
}

impl<T: crate::Config> Pallet<T> {
    /// The capacity an operator has verified, in GiB-equivalents.
    fn capacity_of(bond: &Bond) -> u128 {
        let cfg = Emission::<T>::get();
        u128::from(bond.storage_gib) * u128::from(cfg.storage_gib_weight)
            + u128::from(bond.relay_slots) * u128::from(cfg.relay_slot_gib)
    }

    /// Whether `who` may share in this epoch's pot (ADR-0003 §2).
    fn is_eligible(who: &T::AccountId, epoch: u32, cfg: &EmissionConfig) -> bool {
        if Revoked::<T>::contains_key(who) {
            return false;
        }
        let bond = Bonds::<T>::get(who);
        if Self::bond_value(&bond) < cfg.min_bond {
            return false;
        }
        let Some(since) = InServiceAt::<T>::get(who) else {
            return false;
        };
        if Self::now_secs() < since.saturating_add(u64::from(cfg.min_service_days) * 86_400) {
            return false;
        }
        let Some(last) = LastProof::<T>::get(who) else {
            // Never proved: no pass rate to speak of.
            return false;
        };
        let lookback = cfg.pass_lookback_epochs;
        let from = epoch.saturating_sub(lookback);
        let expected = last.clamp(from, epoch).saturating_sub(from).max(1);
        let missed = crate::Absences::<T>::get(who)
            .iter()
            .filter(|missed_epoch| **missed_epoch >= from)
            .count() as u32;
        let passed = expected.saturating_sub(missed);
        u128::from(passed) * 10_000 / u128::from(expected) >= u128::from(cfg.min_pass_bp)
    }

    /// Median of the eligible capacities, which is what stops one whale from eating the pot.
    pub(crate) fn median(mut capacities: alloc::vec::Vec<u128>) -> u128 {
        if capacities.is_empty() {
            return 0;
        }
        capacities.sort_unstable();
        capacities[capacities.len() / 2]
    }

    /// Weights for one epoch: each capacity clamped at `median_multiple * median`.
    pub(crate) fn clamped_weights(
        capacities: &[u128],
        cfg: &EmissionConfig,
    ) -> alloc::vec::Vec<u128> {
        let median = Self::median(capacities.to_vec());
        let clamp = median.saturating_mul(u128::from(cfg.median_multiple));
        capacities.iter().map(|cap| (*cap).min(clamp)).collect()
    }

    /// Pay out one epoch of emission. Returns the weight it cost.
    pub(crate) fn distribute_emission(epoch: u32) -> Weight {
        let cfg = Emission::<T>::get();
        let emission = epoch_emission(&cfg, epoch);
        let (carry, carry_until) = EmissionCarry::<T>::get();
        let carried = if carry_until > epoch { carry } else { 0 };
        let total = emission.saturating_add(carried);
        if total == 0 {
            return crate::weights::emission();
        }
        // What the pool can still pay is the real ceiling, whatever the curve says.
        let available =
            <T::Currency as Inspect<T::AccountId>>::balance(&T::RewardPool::get()).min(total);
        let validator = cfg.validator_slice(available);
        if validator > 0 {
            let _ = <T::Currency as Mutate<T::AccountId>>::transfer(
                &T::RewardPool::get(),
                &T::ValidatorPool::get(),
                validator,
                frame_support::traits::tokens::Preservation::Expendable,
            );
        }
        let pot = cfg.operator_pot(available);
        let shares = Self::eligible_shares(epoch, &cfg);
        let capacities: alloc::vec::Vec<u128> = shares.iter().map(|s| s.capacity).collect();
        let clamped = Self::clamped_weights(&capacities, &cfg);
        let weight_total: u128 = clamped.iter().copied().sum();
        let ceiling = cfg.operator_ceiling(pot);
        let mut paid = 0u128;
        if let Some(weight_total) = weight_total.into() {
            for (share, weight) in shares.iter().zip(clamped.iter()) {
                let due = pot
                    .checked_mul(*weight)
                    .map(|scaled| scaled / weight_total)
                    .unwrap_or(0)
                    .min(ceiling);
                if due == 0 {
                    continue;
                }
                if <T::Currency as Mutate<T::AccountId>>::transfer(
                    &T::RewardPool::get(),
                    &share.who,
                    due,
                    frame_support::traits::tokens::Preservation::Expendable,
                )
                .is_err()
                {
                    continue;
                }
                paid = paid.saturating_add(due);
            }
        }
        // Unallocated stays in the pool and is carried, but only for a few epochs: after that it
        // folds into the next tier's emission instead of being destroyed or handed to validators.
        let unallocated = pot.saturating_sub(paid);
        let keep = if unallocated > 0 && cfg.max_carry_epochs > 0 {
            EmissionCarry::<T>::put((unallocated, epoch.saturating_add(cfg.max_carry_epochs)));
            unallocated
        } else {
            EmissionCarry::<T>::put((0u128, 0u32));
            0
        };
        Emitted::<T>::mutate(|emitted| *emitted = emitted.saturating_add(paid + validator));
        crate::weights::emission().saturating_add(Weight::from_parts(0, u64::from(keep as u32)))
    }

    fn eligible_shares(epoch: u32, cfg: &EmissionConfig) -> alloc::vec::Vec<Share<T::AccountId>> {
        let mut shares = alloc::vec::Vec::new();
        for who in Providers::<T>::get().iter() {
            if !Self::is_eligible(who, epoch, cfg) {
                continue;
            }
            let capacity = Self::capacity_of(&Bonds::<T>::get(who));
            if capacity > 0 {
                shares.push(Share {
                    who: who.clone(),
                    capacity,
                });
            }
        }
        shares
    }

    /// What the pool still holds, for the API and for tests.
    pub fn pool_balance() -> u128 {
        <T::Currency as Inspect<T::AccountId>>::balance(&T::RewardPool::get())
    }
}
