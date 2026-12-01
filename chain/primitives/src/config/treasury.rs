// SPDX-License-Identifier: GPL-3.0-or-later
//! Issuance, treasury release and treasury control (ADR-0003).
//!
//! The generator is one premine at genesis (`C-ISS-1`, `C-ISS-2`): a fixed supply split into a
//! foundation treasury and a contribution reward pool. "Fixed" is not a constant in logic either —
//! [`TreasuryConfig`] carries it, and genesis refuses to run if the minted amounts differ from it.

/// Why a treasury spend exists. The whitelist is a rule, not a price, so it lives next to the
/// release curve (ADR-0003 §4).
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
pub enum PurposeTag {
    /// Subsidy for a relay operator's verified forwarding work.
    RelaySubsidy,
    /// Subsidy for a storage operator's verified custody work.
    StorageSubsidy,
    /// Bond guarantee standing in for an early operator's self-posted bond.
    BondGuarantee,
    /// Cost of the adversarial audit in ADR-0007 §5.
    Audit,
    /// Client and tooling development grant; only available in the stabilization phase.
    ClientDev,
}

impl PurposeTag {
    /// Whether this purpose may be funded at `month` (1-based months since genesis).
    ///
    /// ADR-0003 §3: the bootstrap phase funds service supply only; client development joins once
    /// the network pays for its own service capacity.
    #[must_use]
    pub const fn allowed_at(self, month: u32, stabilization_starts: u32) -> bool {
        match self {
            Self::RelaySubsidy | Self::StorageSubsidy | Self::BondGuarantee | Self::Audit => true,
            Self::ClientDev => month >= stabilization_starts,
        }
    }

    /// Every tag, so a test can assert the whitelist is closed.
    pub const ALL: [Self; 5] = [
        Self::RelaySubsidy,
        Self::StorageSubsidy,
        Self::BondGuarantee,
        Self::Audit,
        Self::ClientDev,
    ];
}

/// Fixed supply, premine, the dual release curve, the monthly cap and the control transition.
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
pub struct TreasuryConfig {
    /// Total supply minted at genesis, in nano. No inflation follows (ADR-0003 §1).
    pub total_supply: u128,
    /// Share of the supply pre-mined into the treasury, in basis points (30%).
    pub premine_bp: u32,
    /// Length of the bootstrap release phase, in months (24).
    pub bootstrap_months: u32,
    /// Share of the premine released during the bootstrap phase, in basis points (40%).
    pub bootstrap_share_bp: u32,
    /// Length of the stabilization phase, in months (72), starting after the bootstrap phase.
    pub stabilization_months: u32,
    /// Share of the premine released during the stabilization phase, in basis points (60%).
    pub stabilization_share_bp: u32,
    /// Hard cap on any 30-day outflow, in basis points of the genesis balance (2%).
    pub monthly_cap_bp: u32,
    /// Share of one window's release the quota pool may redeem, in basis points (ADR-0002 §4 rule 4:
    /// 0.5%).
    pub quota_pool_bp: u32,
    /// Share of the treasury balance that may stand as bond guarantees, in basis points (20%).
    pub guarantee_cap_bp: u32,
    /// Month at which control hands over from the foundation multisig to the elected council (12).
    pub council_month: u32,
    /// Signers in the genesis foundation multisig (5).
    pub genesis_signers: u32,
    /// Approvals a genesis spend needs (3 of 5).
    pub genesis_threshold: u32,
    /// Seats on the council after the transition (7).
    pub council_seats: u32,
    /// Approvals a council spend needs (4 of 7).
    pub council_threshold: u32,
    /// Days an approved spend stays public and cancellable before it can execute (7).
    pub lock_days: u32,
}

impl Default for TreasuryConfig {
    fn default() -> Self {
        Self::ratified()
    }
}

impl TreasuryConfig {
    /// The ratified defaults of ADR-0003 §1 and §3.
    #[must_use]
    pub const fn ratified() -> Self {
        Self {
            total_supply: 1_000_000_000 * super::NANO_PER_COIN,
            premine_bp: 3_000,
            bootstrap_months: 24,
            bootstrap_share_bp: 4_000,
            stabilization_months: 72,
            stabilization_share_bp: 6_000,
            monthly_cap_bp: 200,
            quota_pool_bp: 50,
            guarantee_cap_bp: 2_000,
            council_month: 12,
            genesis_signers: 5,
            genesis_threshold: 3,
            council_seats: 7,
            council_threshold: 4,
            lock_days: 7,
        }
    }

    /// The premine this config mints into the treasury account.
    #[must_use]
    pub const fn premine(&self) -> u128 {
        self.total_supply * self.premine_bp as u128 / 10_000
    }

    /// The contribution reward pool, which is everything genesis does not pre-mine.
    #[must_use]
    pub const fn reward_pool(&self) -> u128 {
        self.total_supply - self.premine()
    }

    /// Month at which the stabilization phase begins (bootstrap months + 1).
    #[must_use]
    pub const fn stabilization_starts(&self) -> u32 {
        self.bootstrap_months + 1
    }

    /// Last month of the release schedule.
    #[must_use]
    pub const fn release_ends(&self) -> u32 {
        self.bootstrap_months + self.stabilization_months
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn genesis_split_is_thirty_seventy() {
        let cfg = TreasuryConfig::ratified();
        assert_eq!(cfg.premine(), 300_000_000 * super::super::NANO_PER_COIN);
        assert_eq!(cfg.reward_pool(), 700_000_000 * super::super::NANO_PER_COIN);
        assert_eq!(cfg.premine() + cfg.reward_pool(), cfg.total_supply);
    }

    #[test]
    fn release_shares_add_up_to_the_premine() {
        let cfg = TreasuryConfig::ratified();
        assert_eq!(cfg.bootstrap_share_bp + cfg.stabilization_share_bp, 10_000);
        assert_eq!(cfg.release_ends(), 96);
        assert_eq!(cfg.stabilization_starts(), 25);
    }

    #[test]
    fn client_dev_is_closed_during_the_bootstrap_phase() {
        let cfg = TreasuryConfig::ratified();
        assert!(!PurposeTag::ClientDev.allowed_at(24, cfg.stabilization_starts()));
        assert!(PurposeTag::ClientDev.allowed_at(25, cfg.stabilization_starts()));
        assert!(PurposeTag::Audit.allowed_at(1, cfg.stabilization_starts()));
    }
}
