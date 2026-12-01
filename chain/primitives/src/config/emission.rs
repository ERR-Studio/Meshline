// SPDX-License-Identifier: GPL-3.0-or-later
//! The contribution reward pool's parameters and distribution rules (ADR-0003 §2).
//!
//! Every value here is a governance parameter, not a code constant (`C-INC-7`, `B8`): the curve is
//! read from storage, and the tier table is a pure function of these numbers.

use super::economy::NANO_PER_COIN;

/// Parameters of the 700M contribution reward pool.
#[derive(
    Clone,
    Copy,
    PartialEq,
    Eq,
    Debug,
    codec::Encode,
    codec::Decode,
    codec::DecodeWithMemTracking,
    codec::MaxEncodedLen,
    scale_info::TypeInfo,
)]
pub struct EmissionConfig {
    /// What the pool was funded with at genesis (ADR-0003 §1: 700M).
    pub pool: u128,
    /// Length of one decay tier in epochs (ADR-0003 §2: four years, 1461 days).
    pub tier_epochs: u32,
    /// Denominator of the per-epoch rate (2922 = two tiers, which is why the tiers sum to the pool).
    pub tier_denominator: u32,
    /// How many tiers the halving table has before the tail drains at the last rate.
    pub tiers: u32,
    /// Share of an epoch's emission that goes to the block producer, in basis points (15%).
    pub validator_share_bp: u32,
    /// Share of an epoch's emission weighted across operators, in basis points (85%).
    pub operator_share_bp: u32,
    /// Absolute bond floor for eligibility, in nano (ADR-0003 §2: 100 Coin).
    pub min_bond: u128,
    /// Days an operator must have been in service before it earns (30).
    pub min_service_days: u32,
    /// Pass rate an operator must hold over the lookback window, in basis points (99%).
    pub min_pass_bp: u32,
    /// Epochs the pass rate looks back over (30).
    pub pass_lookback_epochs: u32,
    /// Capacity clamp as a multiple of the eligible median (4).
    pub median_multiple: u32,
    /// Hard per-operator ceiling, in basis points of the operator pool (2%).
    pub operator_cap_bp: u32,
    /// Per-epoch income ceiling as a share of the operator's own bond, in basis points (50%).
    ///
    /// The pool may not pay one operator more in an epoch than half of what it has locked. That is
    /// what makes reward capture cost capital rather than traffic: to earn N Coin an epoch an
    /// operator must lock roughly 2N for the lock period, and the unbond cooldown keeps that capital
    /// from rotating. Raising this pays operators faster and makes the pool farmable by anyone with a
    /// small bond; lowering it slows bootstrap and rewards only the deeply bonded.
    ///
    /// **Ratified** by the Captain on 2026-12-01 (option 1: a capital-proportional ceiling rather than
    /// a higher `min_bond`), and reported to raiot for an ADR-0003 amendment.
    pub bond_yield_cap_bp: u32,
    /// How many epochs an unallocated remainder may be carried before it folds into the next tier.
    pub max_carry_epochs: u32,
    /// Capacity multiplier of one relay circuit slot in GiB-equivalents.
    ///
    /// ADR-0003 §2 equates a 10-slot bond with 100 GiB, so one slot counts as ten GiB of verified
    /// capacity. That is what makes a storage operator and a relay operator comparable.
    pub relay_slot_gib: u32,
    /// Capacity of one storage GiB in GiB-equivalents.
    pub storage_gib_weight: u32,
}

impl Default for EmissionConfig {
    fn default() -> Self {
        Self::ratified()
    }
}

impl EmissionConfig {
    /// The ratified defaults, daisy-chained from `NANO_PER_COIN` so each can be read against
    /// ADR-0003 §2 without a calculator.
    #[must_use]
    pub const fn ratified() -> Self {
        Self {
            pool: 700_000_000 * NANO_PER_COIN,
            tier_epochs: 1_461,
            tier_denominator: 2_922,
            tiers: 8,
            validator_share_bp: 1_500,
            operator_share_bp: 8_500,
            min_bond: 100 * NANO_PER_COIN,
            min_service_days: 30,
            min_pass_bp: 9_900,
            pass_lookback_epochs: 30,
            median_multiple: 4,
            operator_cap_bp: 200,
            bond_yield_cap_bp: 5_000,
            max_carry_epochs: 4,
            relay_slot_gib: 10,
            storage_gib_weight: 1,
        }
    }

    /// The block producer's slice of one epoch's emission.
    #[must_use]
    pub const fn validator_slice(&self, emission: u128) -> u128 {
        emission * self.validator_share_bp as u128 / 10_000
    }

    /// The operators' slice of one epoch's emission.
    #[must_use]
    pub const fn operator_pot(&self, emission: u128) -> u128 {
        emission * self.operator_share_bp as u128 / 10_000
    }

    /// The most one operator may take in an epoch, before the median clamp decides the weights.
    #[must_use]
    pub const fn operator_ceiling(&self, operator_pot: u128) -> u128 {
        operator_pot * self.operator_cap_bp as u128 / 10_000
    }

    /// The most one operator may earn in an epoch from the capital it has at risk.
    #[must_use]
    pub const fn bond_income_cap(&self, bond: u128) -> u128 {
        bond * self.bond_yield_cap_bp as u128 / 10_000
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ratified_split_is_fifteen_and_eighty_five() {
        let cfg = EmissionConfig::ratified();
        let emission = 100_000u128;
        assert_eq!(cfg.validator_slice(emission), 15_000);
        assert_eq!(cfg.operator_pot(emission), 85_000);
        assert_eq!(
            cfg.validator_slice(emission) + cfg.operator_pot(emission),
            emission
        );
        assert_eq!(cfg.operator_ceiling(1_000_000), 20_000);
    }

    #[test]
    fn the_tier_table_matches_the_adr_numbers() {
        let cfg = EmissionConfig::ratified();
        assert_eq!(cfg.pool / NANO_PER_COIN, 700_000_000);
        assert_eq!(cfg.tier_epochs, 1_461);
        assert_eq!(cfg.tier_denominator, 2 * cfg.tier_epochs);
    }
}
