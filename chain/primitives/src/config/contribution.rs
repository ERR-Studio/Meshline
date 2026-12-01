// SPDX-License-Identifier: GPL-3.0-or-later
//! Verification and staking policy for contribution proofs (ADR-0002 §4, ADR-0007 §2).
//!
//! Same rule as [`super::EconomyConfig`]: no threshold below may appear as a literal in pallet
//! logic. The penalty ladder is data, so tightening or softening it is a parameter change.

/// How many samples one epoch's storage challenge draws (ADR-0007 §2: 8).
///
/// The ladder below punishes a third absence within 7 days, so 8 samples per epoch is the order of
/// magnitude that catches a permanently missing shard with 99% probability inside that window.
pub const DEFAULT_PDP_SAMPLES: u32 = 8;

/// A rung of the absence penalty ladder (ADR-0007 §2).
#[derive(
    serde::Serialize,
    serde::Deserialize,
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
pub struct AbsencePenalty {
    /// Absences that trigger this rung within the window.
    pub absences: u32,
    /// Window length in epochs.
    pub window_epochs: u32,
    /// Share of the posted bond slashed, in basis points.
    pub slash_bp: u32,
    /// Whether the rung revokes the provider's right to take new work.
    pub revokes_capacity: bool,
}

/// Rules the contribution pallet enforces beyond the price list.
#[derive(
    serde::Serialize,
    serde::Deserialize,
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
pub struct ContributionRules {
    /// Samples per epoch in a storage PDP challenge.
    pub pdp_samples: u32,
    /// Absences required before any penalty at all applies inside the short window.
    pub grace_absences: u32,
    /// Short ladder rung: 3 absences in 7 days.
    pub short_penalty: AbsencePenalty,
    /// Long ladder rung: 5 absences in 30 days.
    pub long_penalty: AbsencePenalty,
    /// Slash for a proof that fails verification outright (any period).
    pub invalid_proof_slash_bp: u32,
    /// Epochs a provider has to appeal an absence before the penalty executes.
    pub appeal_window_epochs: u32,
    /// Bond an appeal must post, in nano.
    pub appeal_bond: u128,
    /// Maximum receipts accepted in one relay batch extrinsic, which bounds its weight.
    pub max_receipts_per_batch: u32,
    /// Maximum shards a provider may commit in one dataset commitment extrinsic.
    pub max_commitments_per_call: u32,
}

impl Default for ContributionRules {
    fn default() -> Self {
        Self::ratified()
    }
}

impl ContributionRules {
    /// The ratified defaults.
    #[must_use]
    pub const fn ratified() -> Self {
        Self {
            pdp_samples: DEFAULT_PDP_SAMPLES,
            grace_absences: 1,
            short_penalty: AbsencePenalty {
                absences: 3,
                window_epochs: 7,
                slash_bp: 1_000,
                revokes_capacity: false,
            },
            long_penalty: AbsencePenalty {
                absences: 5,
                window_epochs: 30,
                slash_bp: 10_000,
                revokes_capacity: true,
            },
            invalid_proof_slash_bp: 10_000,
            appeal_window_epochs: 1,
            appeal_bond: 50 * super::NANO_PER_COIN,
            max_receipts_per_batch: 64,
            max_commitments_per_call: 64,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ladder_escalates() {
        let rules = ContributionRules::ratified();
        assert!(rules.short_penalty.slash_bp < rules.long_penalty.slash_bp);
        assert!(rules.short_penalty.window_epochs <= rules.long_penalty.window_epochs);
        assert!(!rules.short_penalty.revokes_capacity);
        assert!(rules.long_penalty.revokes_capacity);
        assert_eq!(rules.invalid_proof_slash_bp, 10_000);
    }

    #[test]
    fn a_single_absence_is_forgiven() {
        let rules = ContributionRules::ratified();
        assert!(rules.grace_absences < rules.short_penalty.absences);
    }
}
