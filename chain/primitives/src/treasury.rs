//! The foundation release curve as pure arithmetic (ADR-0003 §3).
//!
//! Two linear phases and a hard monthly cap, no floating point and no clock: `month` is an input,
//! and the caller derives it from the block number. Keeping it pure is what makes the curve
//! reviewable — the test table at the bottom is the specification of the schedule.

use crate::config::{PurposeTag, TreasuryConfig};

/// Which side of the schedule a month falls on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TreasuryPhase {
    /// Months 1..=24: 40% of the premine, monthly, for service supply only.
    Bootstrap,
    /// Months 25..=96: the remaining 60%.
    Stabilization,
    /// Past month 96: nothing left to release on schedule.
    Exhausted,
}

/// The phase `month` (1-based) belongs to. Month 0, genesis, is bootstrap.
#[must_use]
pub const fn phase_at(cfg: &TreasuryConfig, month: u32) -> TreasuryPhase {
    if month <= cfg.bootstrap_months {
        TreasuryPhase::Bootstrap
    } else if month <= cfg.release_ends() {
        TreasuryPhase::Stabilization
    } else {
        TreasuryPhase::Exhausted
    }
}

/// Total released by the end of `month`, in nano.
///
/// Linear inside each phase, so month 12 is half of the bootstrap share and month 24 is all of it.
#[must_use]
pub const fn cumulative_release(cfg: &TreasuryConfig, month: u32) -> u128 {
    let premine = cfg.premine();
    let bootstrap_total = premine * cfg.bootstrap_share_bp as u128 / 10_000;
    if month == 0 {
        return 0;
    }
    if month <= cfg.bootstrap_months {
        return bootstrap_total * month as u128 / cfg.bootstrap_months as u128;
    }
    let stabilization_total = premine * cfg.stabilization_share_bp as u128 / 10_000;
    let end = cfg.release_ends();
    let capped = if month < end { month } else { end };
    let months_in = capped - cfg.bootstrap_months;
    bootstrap_total + stabilization_total * months_in as u128 / cfg.stabilization_months as u128
}

/// How much of `month`'s scheduled step the cap still lets through, given the balance that
/// remains in the treasury.
///
/// The cap is 2% of the *current* balance per 30-day window, so a shrinking treasury decelerates
/// the outflow instead of hitting a cliff at month 24 (ADR-0003 §3).
#[must_use]
pub const fn monthly_allowance(cfg: &TreasuryConfig, month: u32, balance: u128) -> u128 {
    let step = cumulative_release(cfg, month).saturating_sub(cumulative_release(cfg, month - 1));
    let cap = balance * cfg.monthly_cap_bp as u128 / 10_000;
    if step < cap {
        step
    } else {
        cap
    }
}

/// What the schedule still has to release after `month`, ignoring claims and the cap.
#[must_use]
pub const fn remaining_schedule(cfg: &TreasuryConfig, month: u32) -> u128 {
    cfg.premine().saturating_sub(cumulative_release(cfg, month))
}

/// Whether `tag` may be funded at `month`, resolving the phase for the caller.
#[must_use]
pub fn purpose_allowed(cfg: &TreasuryConfig, month: u32, tag: PurposeTag) -> bool {
    tag.allowed_at(month, cfg.stabilization_starts())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::NANO_PER_COIN;

    const COIN: u128 = NANO_PER_COIN;

    fn released_in_coins(month: u32) -> u128 {
        cumulative_release(&TreasuryConfig::ratified(), month) / COIN
    }

    #[test]
    fn release_table() {
        // month -> cumulative coins released out of the 300,000,000 premine
        let table = [
            (0u32, 0u128),
            (1, 5_000_000),
            (12, 60_000_000),
            (24, 120_000_000),
            (25, 122_500_000),
            (36, 150_000_000),
            (72, 240_000_000),
            (96, 300_000_000),
            (120, 300_000_000),
        ];
        for (month, expected) in table {
            assert_eq!(released_in_coins(month), expected, "month {month}");
        }
    }

    #[test]
    fn phases_switch_at_the_ratified_months() {
        let cfg = TreasuryConfig::ratified();
        assert_eq!(phase_at(&cfg, 12), TreasuryPhase::Bootstrap);
        assert_eq!(phase_at(&cfg, 24), TreasuryPhase::Bootstrap);
        assert_eq!(phase_at(&cfg, 25), TreasuryPhase::Stabilization);
        assert_eq!(phase_at(&cfg, 96), TreasuryPhase::Stabilization);
        assert_eq!(phase_at(&cfg, 97), TreasuryPhase::Exhausted);
    }

    #[test]
    fn the_cap_is_loose_early_and_binding_later() {
        let cfg = TreasuryConfig::ratified();
        let fresh = cfg.premine();
        // 2% of 300M is 6M, above the 5M monthly step: no constraint in the first months.
        assert_eq!(monthly_allowance(&cfg, 1, fresh), 5_000_000 * COIN);
        // A treasury down to 100M caps the month at 2M instead of the 5M step.
        assert_eq!(
            monthly_allowance(&cfg, 1, 100_000_000 * COIN),
            2_000_000 * COIN
        );
    }

    #[test]
    fn nothing_is_released_after_the_schedule_ends() {
        let cfg = TreasuryConfig::ratified();
        assert_eq!(monthly_allowance(&cfg, 97, cfg.premine()), 0);
        assert_eq!(remaining_schedule(&cfg, 96), 0);
        assert_eq!(remaining_schedule(&cfg, 48), 120_000_000 * COIN);
    }

    #[test]
    fn the_rate_never_exceeds_the_monthly_cap() {
        let cfg = TreasuryConfig::ratified();
        let mut balance = cfg.premine();
        let mut released = 0u128;
        for month in 1..=96u32 {
            let allowance = monthly_allowance(&cfg, month, balance);
            assert!(
                allowance <= balance * 200 / 10_000,
                "month {month} broke the 2% cap"
            );
            balance -= allowance;
            released += allowance;
        }
        // A treasury drawn down at the cap shrinks geometrically: 96 months of 2% does not empty
        // it, so the cap alone can never turn the premine into a fire sale.
        assert_eq!(released, 251_275_034_281_187_007);
        assert!(released < cfg.premine());
        assert_eq!(balance, cfg.premine() - released);
    }
}
