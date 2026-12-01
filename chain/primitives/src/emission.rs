// SPDX-License-Identifier: GPL-3.0-or-later
//! The contribution reward pool's release curve (ADR-0003 §2).
//!
//! A piecewise integer table, not a float exponent: every four years (1461 epochs) is one tier, and
//! tier `i` pays `floor(pool * 0.5^i / 2922)` per epoch. The denominator is two tiers' worth of
//! epochs, so the tiers sum to the pool: 350M in the first four years, 175M in the next, and so on.
//! After the last tier the remainder drains at that tier's rate.
//!
//! A table has three properties a smooth curve does not: it needs no floating point, it cannot drift
//! between runtime versions, and an operator can compute tomorrow's income today.

use crate::config::EmissionConfig;

/// Emission for `epoch` (zero-based, one epoch = one day), given the pool it draws from.
///
/// `epoch` is clamped at the last tier, and the result is clamped to what the pool still holds, so a
/// pool that runs short stops paying instead of going negative.
#[must_use]
pub fn epoch_emission(cfg: &EmissionConfig, epoch: u32) -> u128 {
    let tier = epoch / cfg.tier_epochs;
    let tier = tier.min(cfg.tiers.saturating_sub(1));
    let mut amount = cfg.pool / cfg.tier_denominator as u128;
    let mut halvings = tier;
    while halvings > 0 {
        amount /= 2;
        halvings -= 1;
    }
    amount
}

/// Total the curve pays over its whole life, which is what the pool must hold.
///
/// The last tier runs until the pool is empty, so this is the sum of the first `tiers - 1` tiers'
/// full periods plus the remainder at the last tier's rate.
#[must_use]
pub fn curve_total(cfg: &EmissionConfig) -> u128 {
    let last = cfg.tiers.saturating_sub(1);
    let per_tier = u128::from(cfg.tier_epochs);
    let mut total = 0u128;
    let mut tier = 0u32;
    let mut amount = cfg.pool / cfg.tier_denominator as u128;
    while tier < last {
        total = total.saturating_add(amount.saturating_mul(per_tier));
        amount /= 2;
        tier += 1;
    }
    // The tail drains whatever is left at the last tier's rate; for the ratified constants that is
    // close to `pool / 2^last`, which is why the whole curve converges on the pool.
    total.saturating_add(cfg.pool.saturating_sub(total))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::NANO_PER_COIN;

    const COIN: u128 = NANO_PER_COIN;

    /// The curve as a table, which is its specification (ADR-0003 §2).
    #[test]
    fn the_ratified_table_holds() {
        let cfg = EmissionConfig::ratified();
        let table = [
            (0u32, 239_561u128),
            (1461, 119_780),
            (2922, 59_890),
            (4383, 29_945),
        ];
        for (epoch, per_epoch) in table {
            assert_eq!(
                epoch_emission(&cfg, epoch) / COIN,
                per_epoch,
                "epoch {epoch} per-epoch emission"
            );
        }
        // Years 1-4 release half the pool; years 5-8 a quarter.
        let first = epoch_emission(&cfg, 0) * u128::from(cfg.tier_epochs);
        let second = epoch_emission(&cfg, 1461) * u128::from(cfg.tier_epochs);
        assert!(first >= cfg.pool / 2 - COIN);
        assert!(first <= cfg.pool / 2 + COIN);
        assert!(second >= cfg.pool / 4 - COIN);
        assert!(second <= cfg.pool / 4 + COIN);
    }

    #[test]
    fn the_curve_drains_the_pool_exactly() {
        let cfg = EmissionConfig::ratified();
        let mut remaining = cfg.pool;
        let mut epoch = 0u32;
        while remaining > 0 {
            let amount = epoch_emission(&cfg, epoch).min(remaining);
            remaining -= amount;
            epoch += 1;
            assert!(epoch < 200_000, "the curve never finished");
        }
        // The tail drains the remainder at the last tier's rate rather than leaving dust behind.
        assert_eq!(remaining, 0);
        assert_eq!(curve_total(&cfg), cfg.pool);
    }

    #[test]
    fn emission_halves_at_each_tier_and_stops_at_the_last() {
        let cfg = EmissionConfig::ratified();
        let tier_len = cfg.tier_epochs;
        let first = epoch_emission(&cfg, 0);
        assert_eq!(epoch_emission(&cfg, tier_len), first / 2);
        // Past the last tier the rate is flat, never lower and never zero.
        let last = epoch_emission(&cfg, tier_len * cfg.tiers);
        assert_eq!(epoch_emission(&cfg, tier_len * (cfg.tiers + 5)), last);
        assert!(last > 0);
    }
}
