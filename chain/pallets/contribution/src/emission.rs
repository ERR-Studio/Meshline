// SPDX-License-Identifier: GPL-3.0-or-later
//! Paying the contribution pool out by verified capacity (ADR-0003 §2).
//!
//! The share is anchored to capacity the chain has actually verified, not to bytes forwarded, not to
//! fees received, and not to the number of identities: traffic- and fee-proportional shares are
//! farmable by sending to yourself, and equal shares are farmable by splitting one stake into many
//! tiny identities. Capacity costs the attacker the disk or the circuits it claims, and a PDP
//! challenge can take it away again.
//!
//! Per epoch: `min(capacity_i, median_multiple * median)` weights the operator pot, each operator is
//! capped at `operator_cap_bp` of it, and whatever is left over is carried for a few epochs before it
//! folds into a later tier rather than being destroyed or handed to validators.

use frame_support::{
    traits::{
        fungible::{Inspect, Mutate},
        Get,
    },
    weights::Weight,
};
use meshline_chain_primitives::{epoch_emission, EmissionConfig};

use crate::{
    types::Bond, Bonds, Datasets, Emission, EmissionCarry, Emitted, FoldedRemainder, InServiceAt,
    Pallet, Revoked, RewardProviders,
};

/// One operator's verified capacity and who earned it.
struct Share<AccountId> {
    who: AccountId,
    capacity: u128,
}

impl<T: crate::Config> Pallet<T> {
    /// Capacity the chain has verified for `who` in `epoch`, never more than the bond backs.
    ///
    /// Storage counts **whole GiB** of the shards the provider actually anchored and committed, so a
    /// 100 GiB bond over a 4 KiB dataset is worth nothing here. It floors rather than rounds up:
    /// rounding up would hand every sub-GiB commitment a full GiB of weight.
    ///
    /// Relay capacity is the bytes the operator settled receipts for *in this epoch*, capped by what
    /// its slots could carry and counted in whole GiB. A single tiny receipt therefore buys a tiny
    /// share instead of the whole slot weight, and a relay under one GiB of paid traffic in an epoch
    /// earns nothing from the pool that epoch — the granularity is stated here so it is a documented
    /// property rather than a surprise.
    fn verified_capacity(
        who: &T::AccountId,
        bond: &Bond,
        epoch: u32,
        cfg: &EmissionConfig,
    ) -> u128 {
        let committed = Datasets::<T>::get(who)
            .map(|dataset| {
                u64::from(dataset.shards)
                    .saturating_mul(u64::from(dataset.chunks))
                    .saturating_mul(4_096)
            })
            .unwrap_or(0);
        let storage_gib = u32::try_from(committed / (1 << 30)).unwrap_or(u32::MAX);
        let storage_gib = storage_gib.min(bond.storage_gib);
        // Cap the bytes first and convert once, so the whole-GiB granularity applies to the
        // operator's own traffic rather than to a truncated intermediate.
        let relay_cap_gib = u128::from(bond.relay_slots) * u128::from(cfg.relay_slot_gib);
        let relay_bytes = u128::from(crate::RelayBytes::<T>::get((epoch, who.clone())));
        let relay_gib = relay_bytes.min(relay_cap_gib * (1u128 << 30)) / (1u128 << 30);
        u128::from(storage_gib) * u128::from(cfg.storage_gib_weight) + relay_gib
    }

    /// Whether `who` may share in this epoch's pot (ADR-0003 §2).
    ///
    /// `epoch` is the *challenge* epoch, the same clock `LastProof` and `Absences` are recorded in;
    /// the emission index is a different counter and comparing the two would deny rewards to honest
    /// operators.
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
        let lookback = cfg.pass_lookback_epochs;
        let from = epoch.saturating_sub(lookback);
        let expected = lookback.max(1);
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
    ///
    /// `index` drives the decay curve; `epoch` is the closing challenge epoch and drives eligibility.
    pub(crate) fn distribute_emission(index: u32, epoch: u32) -> Weight {
        let cfg = Emission::<T>::get();
        let emission = epoch_emission(&cfg, index);
        let (carried, carried_since) = EmissionCarry::<T>::get();
        // ADR-0003 §2: a remainder is carried for at most `max_carry_epochs`, then folded into the
        // later tiers. Folding returns it to the pool, where every later epoch's emission pays it out
        // of the same account — never destroyed, never paid to validators. The fold is recorded so it
        // is visible rather than implied.
        let live_carry = if index.saturating_sub(carried_since) < cfg.max_carry_epochs {
            carried
        } else {
            if carried > 0 {
                FoldedRemainder::<T>::mutate(|folded| *folded = folded.saturating_add(carried));
            }
            0
        };
        if emission == 0 && live_carry == 0 {
            return crate::weights::emission();
        }
        let pool = T::RewardPool::get();
        let available = <T::Currency as Inspect<T::AccountId>>::balance(&pool);
        // The validator slice is cut from this epoch's emission only: carried money was already
        // reserved for operators, and routing it through the split would pay validators twice.
        let validator = cfg.validator_slice(emission).min(available);
        if validator > 0 {
            let _ = <T::Currency as Mutate<T::AccountId>>::transfer(
                &pool,
                &T::ValidatorPool::get(),
                validator,
                frame_support::traits::tokens::Preservation::Expendable,
            );
        }
        // A folded tranche is paid in the next pot, once: this is what "fold into the later tiers"
        // means in practice, and it is why the fold is state rather than a comment.
        let folded = FoldedRemainder::<T>::take();
        let pot = cfg
            .operator_pot(emission)
            .saturating_add(live_carry)
            .saturating_add(folded)
            .min(available.saturating_sub(validator));
        let shares = Self::eligible_shares(epoch, &cfg);
        let capacities: alloc::vec::Vec<u128> = shares.iter().map(|s| s.capacity).collect();
        let clamped = Self::clamped_weights(&capacities, &cfg);
        let weight_total: u128 = clamped.iter().copied().sum();
        let ceiling = cfg.operator_ceiling(pot);
        let mut paid = 0u128;
        for (share, weight) in shares.iter().zip(clamped.iter()) {
            let Some(weight_total) = weight_total.into() else {
                break;
            };
            let due = pot
                .checked_mul(*weight)
                .map(|scaled| scaled / weight_total)
                .unwrap_or(0)
                .min(ceiling)
                // Reward capture costs capital: an operator cannot earn more in an epoch than its own
                // bond allows, whatever the pot and its weight say.
                .min(cfg.bond_income_cap(Self::bond_value(&Bonds::<T>::get(&share.who))));
            if due == 0 {
                continue;
            }
            if <T::Currency as Mutate<T::AccountId>>::transfer(
                &pool,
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
        // Record the age of the oldest unspent tranche, so a carry cannot renew its own deadline.
        let unallocated = pot.saturating_sub(paid);
        if unallocated > 0 {
            let since = if live_carry > 0 { carried_since } else { index };
            EmissionCarry::<T>::put((unallocated, since));
        } else {
            EmissionCarry::<T>::put((0u128, 0u32));
        }
        Emitted::<T>::mutate(|emitted| *emitted = emitted.saturating_add(paid + validator));
        crate::weights::emission()
    }

    fn eligible_shares(epoch: u32, cfg: &EmissionConfig) -> alloc::vec::Vec<Share<T::AccountId>> {
        let mut shares = alloc::vec::Vec::new();
        // Both lists: the audited one holds every storage operator regardless of reward-list
        // pressure, and the reward list adds relay-only operators. Neither can crowd the other out.
        let candidates = crate::Providers::<T>::get()
            .into_iter()
            .chain(RewardProviders::<T>::get());
        let mut seen: alloc::vec::Vec<T::AccountId> = alloc::vec::Vec::new();
        for who in candidates {
            if seen.contains(&who) || !Self::is_eligible(&who, epoch, cfg) {
                continue;
            }
            seen.push(who.clone());
            let bond = Bonds::<T>::get(&who);
            let capacity = Self::verified_capacity(&who, &bond, epoch, cfg);
            if capacity > 0 {
                shares.push(Share { who, capacity });
            }
        }
        shares
    }

    /// What the pool still holds, for the API and for tests.
    pub fn pool_balance() -> u128 {
        <T::Currency as Inspect<T::AccountId>>::balance(&T::RewardPool::get())
    }
}
