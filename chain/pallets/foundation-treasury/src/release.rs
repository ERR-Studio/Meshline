// SPDX-License-Identifier: GPL-3.0-or-later
//! The month counter, the release allowance, and the 30-day window bookkeeping.

use frame_support::{ensure, pallet_prelude::DispatchResult};
use meshline_chain_primitives::{
    cumulative_release, purpose_allowed, PurposeTag, TreasuryConfig, SECONDS_PER_DAY,
};

use crate::{Error, GenesisAt, Pallet, Policy, ReleasedThisWindow, ReleasedTotal, WindowStart};

/// Days a treasury month is measured in, per ADR-0003 §3.
pub const DAYS_PER_MONTH: u64 = 30;

impl<T: crate::Config> Pallet<T> {
    /// The month the chain is in, 1-based.
    #[must_use]
    pub fn month_now() -> u32 {
        let started = GenesisAt::<T>::get();
        let elapsed_days = Self::now_secs().saturating_sub(started) / SECONDS_PER_DAY;
        (elapsed_days / DAYS_PER_MONTH) as u32 + 1
    }

    /// Open the current 30-day window if the clock has rolled past the previous one.
    pub(crate) fn roll_window() {
        let now = Self::now_secs();
        let start = WindowStart::<T>::get();
        if now.saturating_sub(start) >= DAYS_PER_MONTH * SECONDS_PER_DAY {
            WindowStart::<T>::put(now);
            ReleasedThisWindow::<T>::put(0u128);
            crate::QuotaRedeemedThisWindow::<T>::put(0u128);
        }
    }

    /// What the treasury may still pay out right now.
    ///
    /// The smaller of what the plan still owes up to this month and what one 30-day window may pay.
    ///
    /// The window cap is 2% of the **genesis** balance (ADR-0003 §3), not of the current one: with a
    /// shrunk balance the cap would fall below the scheduled step and the plan could never finish. What
    /// a month does not release is carried forward rather than forfeited, so a governance pause does
    /// not silently shorten the curve; the window cap is what keeps a catch-up from becoming one large
    /// outflow.
    #[must_use]
    pub fn allowance_now() -> u128 {
        let policy = Policy::<T>::get();
        let window = (policy.premine() * u128::from(policy.monthly_cap_bp) / 10_000)
            .saturating_sub(ReleasedThisWindow::<T>::get());
        let owed = cumulative_release(&policy, Self::month_now())
            .saturating_sub(ReleasedTotal::<T>::get());
        owed.min(window)
    }

    /// Refuse a spend the schedule or the cap does not cover.
    pub(crate) fn ensure_within_allowance(amount: u128) -> DispatchResult {
        ensure!(amount > 0, Error::<T>::ZeroAmount);
        ensure!(
            amount <= Self::allowance_now(),
            Error::<T>::ExceedsReleaseCap
        );
        Ok(())
    }

    /// Refuse a purpose the current phase does not fund.
    pub(crate) fn ensure_purpose(policy: &TreasuryConfig, purpose: PurposeTag) -> DispatchResult {
        ensure!(
            purpose_allowed(policy, Self::month_now(), purpose),
            Error::<T>::PurposeNotAllowed
        );
        Ok(())
    }

    /// Record an outflow against the window and the lifetime total.
    pub(crate) fn record_outflow(amount: u128) {
        ReleasedThisWindow::<T>::mutate(|released| *released = released.saturating_add(amount));
        ReleasedTotal::<T>::mutate(|released| *released = released.saturating_add(amount));
    }

    /// Spare balance the treasury can still stand as a bond guarantee for (ADR-0003 §3).
    #[must_use]
    pub fn guarantee_headroom() -> u128 {
        let policy = Policy::<T>::get();
        let cap = Self::balance() * u128::from(policy.guarantee_cap_bp) / 10_000;
        cap.saturating_sub(crate::Guarantees::<T>::get())
    }
}
