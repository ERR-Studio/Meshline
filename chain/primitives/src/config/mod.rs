// SPDX-License-Identifier: GPL-3.0-or-later
//! One documented config type per policy area.
//!
//! They are plain data: `no_std`, integer-only, `Encode`/`Decode` so a pallet can keep them in
//! storage and a client can read them back. Changing a number is a governance parameter change,
//! never a code change (`C-INC-7`, `B8`).

mod contribution;
mod economy;
mod emission;
mod treasury;

pub use contribution::{AbsencePenalty, ContributionRules};
pub use economy::{
    EconomyConfig, BYTES_PER_GIB, BYTES_PER_KIB, BYTES_PER_MIB, NANO_PER_COIN, SECONDS_PER_DAY,
};
pub use emission::EmissionConfig;
pub use treasury::{PurposeTag, TreasuryConfig};

/// Read access to the live price list.
///
/// The ledger owns the parameter storage; the other pallets read through this seam instead of
/// keeping a second copy, so a governance change to a rate reaches every consumer at once.
pub trait EconomyProvider {
    /// The price list and windows in force right now.
    fn economy() -> EconomyConfig;
}
