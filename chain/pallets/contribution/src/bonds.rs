// SPDX-License-Identifier: GPL-3.0-or-later
//! Bonding, the sybil gate, and the activation subsidy (ADR-0002 §4).
//!
//! A bond is a *hold*, not a transfer: the funds stay owned by the operator, and the pallet can
//! release them or slash them. Nothing here pays for capacity that has not been paid for.

use frame_support::{
    ensure,
    pallet_prelude::DispatchResult,
    traits::{
        fungible::{InspectHold, Mutate, MutateHold},
        tokens::Precision,
        Get, Time,
    },
};

use pallet_meshline_ledger::quota::QuotaGranter;

use crate::{types::Bond, Bonds, Error, Event, HoldReason, Pallet, Revoked, UnbondAt};

impl<T: crate::Config> Pallet<T> {
    /// Bond for `slots` relay circuits.
    pub(crate) fn add_relay_bond(who: &T::AccountId, slots: u32) -> DispatchResult {
        ensure!(slots > 0, Error::<T>::BondTooSmall);
        Self::mark_in_service(who);
        let amount = Self::economy().relay_bond(slots);
        let mut bond = Bonds::<T>::get(who);
        Self::hold_bond(who, amount)?;
        bond.relay_slots = bond.relay_slots.saturating_add(slots);
        Bonds::<T>::insert(who, bond);
        Self::deposit_event(Event::Bonded {
            who: who.clone(),
            relay_slots: slots,
            storage_gib: 0,
            amount,
        });
        Ok(())
    }

    /// Bond for `gib` GiB of storage capacity.
    pub(crate) fn add_storage_bond(who: &T::AccountId, gib: u32) -> DispatchResult {
        ensure!(gib > 0, Error::<T>::BondTooSmall);
        Self::mark_in_service(who);
        let amount = Self::economy().storage_bond(gib);
        let mut bond = Bonds::<T>::get(who);
        Self::hold_bond(who, amount)?;
        bond.storage_gib = bond.storage_gib.saturating_add(gib);
        Bonds::<T>::insert(who, bond);
        // Only storage obligations are audited, so only they join the sweep list (C-INC-1 keeps the
        // relay role independent: a relay-only account must never accrue storage absences).
        Self::add_provider(who)?;
        Self::deposit_event(Event::Bonded {
            who: who.clone(),
            relay_slots: 0,
            storage_gib: gib,
            amount,
        });
        Ok(())
    }

    /// Post the activation bond and take the one-time fee quota.
    ///
    /// A new identity must lock `bond_activation` for `activation_lock_secs` to be eligible, which is
    /// what makes a sybil identity cost more than the quota it can spend (ADR-0002 §4 rule 4).
    pub(crate) fn activate(who: &T::AccountId) -> DispatchResult {
        ensure!(
            !crate::Activated::<T>::contains_key(who),
            Error::<T>::AlreadyActivated
        );
        let mut bond = Bonds::<T>::get(who);
        ensure!(!bond.activated, Error::<T>::AlreadyActivated);
        let economy = Self::economy();
        Self::hold_bond(who, economy.bond_activation)?;
        bond.activated = true;
        Bonds::<T>::insert(who, bond);
        // Permanent, so withdrawing and re-bonding cannot collect a second subsidy.
        crate::Activated::<T>::insert(who, ());
        // An unbond scheduled *before* activation must not hand the bond back early: the quota's
        // premise is that the capital behind it stays locked for the activation window.
        let unlock = Self::now_secs().saturating_add(economy.activation_lock_secs);
        if UnbondAt::<T>::get(who).is_some_and(|at| at < unlock) {
            UnbondAt::<T>::insert(who, unlock);
        }
        let quota = economy.activation_quota;
        T::Quota::grant_quota(who, quota).map_err(|_| Error::<T>::QuotaUnavailable)?;
        Self::deposit_event(Event::Activated {
            who: who.clone(),
            quota,
        });
        Ok(())
    }

    /// Start the unbond cooldown.
    pub(crate) fn begin_unbond(who: &T::AccountId) -> DispatchResult {
        ensure!(
            !Bonds::<T>::get(who).is_empty(),
            Error::<T>::NothingToUnbond
        );
        // An activated identity's bond is locked for the longer activation window, not the 14-day
        // unbond cooldown: the quota is only defensible if the capital behind it stays put.
        let economy = Self::economy();
        let cooldown = if Bonds::<T>::get(who).activated {
            economy
                .activation_lock_secs
                .max(economy.unbond_cooldown_secs)
        } else {
            economy.unbond_cooldown_secs
        };
        let at = Self::now_secs().saturating_add(cooldown);
        UnbondAt::<T>::insert(who, at);
        Self::deposit_event(Event::UnbondScheduled {
            who: who.clone(),
            at,
        });
        Ok(())
    }

    /// Release a bond whose cooldown has elapsed.
    pub(crate) fn withdraw(who: &T::AccountId) -> DispatchResult {
        let at = UnbondAt::<T>::get(who).ok_or(Error::<T>::NothingToUnbond)?;
        ensure!(Self::now_secs() >= at, Error::<T>::UnbondTooEarly);
        let bond = Bonds::<T>::get(who);
        let amount = Self::bond_value(&bond);
        <T::Currency as MutateHold<T::AccountId>>::release(
            &Self::hold_reason(),
            who,
            amount,
            Precision::BestEffort,
        )?;
        let was_storage = bond.storage_gib > 0;
        Bonds::<T>::remove(who);
        UnbondAt::<T>::remove(who);
        // Service ends with the bond: the reward clock restarts if the account comes back, so an
        // unbonded gap can never be counted as thirty days in service.
        crate::InServiceAt::<T>::remove(who);
        crate::RewardProviders::<T>::mutate(|providers| providers.retain(|who_it| who_it != who));
        if was_storage {
            // The storage obligation ends with the bond, so the dataset commitment goes too:
            // otherwise an unbonded provider could keep proving and earning rent.
            crate::Datasets::<T>::remove(who);
            Self::remove_provider(who);
        }
        Self::deposit_event(Event::Unbonded {
            who: who.clone(),
            amount,
        });
        Ok(())
    }

    /// Start the eligibility clock the first time an operator bonds, and put it on the reward list.
    ///
    /// Service is continuous: `withdraw` clears the clock, so an unbonded gap is not service.
    fn mark_in_service(who: &T::AccountId) {
        if !crate::InServiceAt::<T>::contains_key(who) {
            crate::InServiceAt::<T>::insert(who, Self::now_secs());
        }
        // Best effort: the reward list is bounded, and a full list must never stop anyone from
        // bonding storage or circuits. An account that misses the list simply earns nothing until a
        // slot frees up, which is the safe direction for a payout list.
        let mut listed = false;
        crate::RewardProviders::<T>::mutate(|providers| {
            if providers.contains(who) {
                listed = true;
                return;
            }
            listed = providers.try_push(who.clone()).is_ok();
        });
        if !listed {
            // Nothing about bonding fails for this, but the account must know it is not on the payout
            // list: rebonding retries, and a freed slot is what lets it in.
            Self::deposit_event(Event::RewardListFull { who: who.clone() });
        }
    }

    /// Take part of a bond as a penalty, sending it to the treasury account.
    ///
    /// Returns what was actually taken, which may be less than asked when the hold is smaller.
    pub(crate) fn slash(who: &T::AccountId, amount: u128) -> u128 {
        let released = <T::Currency as MutateHold<T::AccountId>>::release(
            &Self::hold_reason(),
            who,
            amount,
            Precision::BestEffort,
        )
        .unwrap_or(0);
        if released > 0 {
            let _ = <T::Currency as Mutate<T::AccountId>>::transfer(
                who,
                &T::TreasuryAccount::get(),
                released,
                frame_support::traits::tokens::Preservation::Expendable,
            );
        }
        released
    }

    /// Money currently held for this account's bond.
    #[must_use]
    pub fn bond_value(bond: &Bond) -> u128 {
        let economy = Self::economy();
        economy.relay_bond(bond.relay_slots)
            + economy.storage_bond(bond.storage_gib)
            + if bond.activated {
                economy.bond_activation
            } else {
                0
            }
    }

    /// Refuse to earn when the account's capacity was revoked or never bonded.
    pub(crate) fn ensure_relay_capacity(who: &T::AccountId) -> DispatchResult {
        ensure!(
            !Revoked::<T>::contains_key(who),
            Error::<T>::CapacityRevoked
        );
        ensure!(
            Bonds::<T>::get(who).relay_slots > 0,
            Error::<T>::NoRelaySlot
        );
        Ok(())
    }

    /// Refuse to serve storage above the declared, bonded capacity.
    pub(crate) fn ensure_storage_capacity(who: &T::AccountId, gib: u32) -> DispatchResult {
        ensure!(
            !Revoked::<T>::contains_key(who),
            Error::<T>::CapacityRevoked
        );
        ensure!(
            Bonds::<T>::get(who).storage_gib >= gib,
            Error::<T>::BondTooSmall
        );
        Ok(())
    }

    fn hold_reason() -> T::RuntimeHoldReason {
        HoldReason::ContributionBond.into()
    }

    fn hold_bond(who: &T::AccountId, amount: u128) -> DispatchResult {
        <T::Currency as MutateHold<T::AccountId>>::hold(&Self::hold_reason(), who, amount)
    }

    pub(crate) fn now_secs() -> u64 {
        T::Time::now() / 1_000
    }
}

impl<T: crate::Config> Pallet<T> {
    /// Balance currently held for `who`.
    #[must_use]
    pub fn held(who: &T::AccountId) -> u128 {
        <T::Currency as InspectHold<T::AccountId>>::balance_on_hold(&Self::hold_reason(), who)
    }
}
