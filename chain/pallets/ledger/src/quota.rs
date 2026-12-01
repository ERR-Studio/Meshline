// SPDX-License-Identifier: GPL-3.0-or-later
//! The activation fee quota (ADR-0002 §4 rule 4).
//!
//! A new identity's 0.5 Coin is a *quota*, not money: it pays that identity's own message fees and
//! storage rent, it is held against the identity rather than in its balance, it cannot be
//! transferred or withdrawn, and it lapses after `quota_validity_secs`. When it is spent, Coin moves
//! from the treasury's quota pool straight to the operator being paid, so the identity never holds a
//! transferable balance it could launder into its own pocket.
//!
//! Two ceilings bound the pool as a whole: whatever the pool account actually holds, and the
//! monthly redemption cap the treasury enforces through `QuotaBudget`.
//!
//! **Property:** a quota can only ever pay a fee sink or a rent escrow, never anything refundable.
//! The message escrow is excluded for exactly that reason — it returns to the sender at its time to
//! live, so pool money paid into it could come back to the holder as a refund, which would make a
//! non-transferable quota redeemable.

use frame_support::{
    ensure,
    pallet_prelude::DispatchResult,
    traits::{
        fungible::{Inspect, Mutate},
        tokens::Preservation,
        Get,
    },
};

use crate::{types::Quota, Economy, Error, Event, Pallet, QuotaRedeemed, Quotas};

/// What the contribution pallet asks for when a new identity activates: one quota, once.
pub trait QuotaGranter<AccountId> {
    /// Grant `who` a quota of `amount` nano.
    ///
    /// # Errors
    ///
    /// Fails when the identity already holds a quota.
    fn grant_quota(who: &AccountId, amount: u128) -> DispatchResult;
}

impl<T: crate::Config> QuotaGranter<T::AccountId> for Pallet<T> {
    fn grant_quota(who: &T::AccountId, amount: u128) -> DispatchResult {
        Pallet::<T>::grant_quota(who, amount)
    }
}

/// What the treasury tells the ledger about the quota pool's monthly budget.
///
/// The pool's outflow is capped at a share of the treasury's monthly release (ADR-0002 §4 rule 4),
/// which only the treasury knows, so the ledger asks rather than assumes.
pub trait QuotaBudget {
    /// Nano the pool may still pay out this window.
    fn quota_headroom() -> u128;
    /// Record a redemption against that window.
    fn record_quota_redemption(amount: u128);
}

impl<T: crate::Config> Pallet<T> {
    /// Give `who` a quota of `amount` nano that lapses after the validity window.
    ///
    /// Granted once per identity: the caller (the contribution pallet) has already checked the
    /// permanent activation marker, and this refuses a second grant regardless.
    pub(crate) fn grant_quota(who: &T::AccountId, amount: u128) -> DispatchResult {
        ensure!(amount > 0, Error::<T>::ZeroQuota);
        ensure!(!Quotas::<T>::contains_key(who), Error::<T>::QuotaExists);
        let expires_at = Self::now_secs().saturating_add(Economy::<T>::get().quota_validity_secs);
        Quotas::<T>::insert(
            who,
            Quota {
                granted: amount,
                remaining: amount,
                expires_at,
            },
        );
        Self::deposit_event(Event::QuotaGranted {
            who: who.clone(),
            amount,
            expires_at,
        });
        Ok(())
    }

    /// Quota `who` can still spend: zero once it has lapsed.
    #[must_use]
    pub fn quota_of(who: &T::AccountId) -> Quota {
        let now = Self::now_secs();
        Quotas::<T>::get(who)
            .map(|quota| {
                if now <= quota.expires_at {
                    quota
                } else {
                    Quota {
                        remaining: 0,
                        ..quota
                    }
                }
            })
            .unwrap_or_default()
    }

    /// Pay up to `want` of `who`'s quota to `dest` out of the pool, returning what it covered.
    ///
    /// Never pays the holder: the money leaves the pool and lands on the operator, so a quota cannot
    /// be converted into a transferable balance here.
    pub(crate) fn spend_quota(who: &T::AccountId, want: u128, dest: &T::AccountId) -> u128 {
        if want == 0 {
            return 0;
        }
        let Some(mut quota) = Quotas::<T>::get(who) else {
            return 0;
        };
        if Self::now_secs() > quota.expires_at || quota.remaining == 0 {
            return 0;
        }
        let pool = T::QuotaPool::get();
        let balance = <T::Currency as Inspect<T::AccountId>>::balance(&pool);
        let covered = want
            .min(quota.remaining)
            .min(balance)
            .min(T::QuotaBudget::quota_headroom());
        if covered == 0 {
            return 0;
        }
        if <T::Currency as Mutate<T::AccountId>>::transfer(
            &pool,
            dest,
            covered,
            Preservation::Expendable,
        )
        .is_err()
        {
            return 0;
        }
        quota.remaining -= covered;
        Quotas::<T>::insert(who, quota);
        T::QuotaBudget::record_quota_redemption(covered);
        QuotaRedeemed::<T>::mutate(|paid| *paid = paid.saturating_add(covered));
        Self::deposit_event(Event::QuotaSpent {
            who: who.clone(),
            amount: covered,
            remaining: quota.remaining,
        });
        covered
    }

    /// Drop a lapsed quota. Anyone may call it; it moves no money.
    pub(crate) fn drop_lapsed_quota(who: &T::AccountId) -> DispatchResult {
        let quota = Quotas::<T>::get(who).ok_or(Error::<T>::UnknownQuota)?;
        ensure!(
            Self::now_secs() > quota.expires_at,
            Error::<T>::QuotaStillValid
        );
        Quotas::<T>::remove(who);
        Self::deposit_event(Event::QuotaExpired {
            who: who.clone(),
            unspent: quota.remaining,
        });
        Ok(())
    }

    /// What the pool account currently holds, for the API and for tests.
    #[must_use]
    pub fn pool_balance() -> u128 {
        <T::Currency as Inspect<T::AccountId>>::balance(&T::QuotaPool::get())
    }
}
