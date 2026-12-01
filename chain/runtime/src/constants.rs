// SPDX-License-Identifier: GPL-3.0-or-later
//! Runtime constants: block shape, fees, and the chain's identity.
//!
//! The economic numbers are *not* here. Rates, bonds and release phases live in the pallets'
//! on-chain parameters (`EconomyConfig`, `ContributionRules`, `TreasuryConfig`) because
//! `C-INC-7` and `B8` forbid them being compile-time constants.

use frame_support::{parameter_types, weights::Weight};

/// Expected block weight: 2 seconds of compute, half of it normal dispatch.
pub const AVERAGE_ON_INITIALIZE_RATIO: u64 = 10;
/// Two seconds of block time.
pub const MAXIMUM_BLOCK_WEIGHT: Weight = Weight::from_parts(2_000_000_000_000, 5 * 1024 * 1024);
/// Length bound of a block's encoded extrinsics.
pub const MAXIMUM_BLOCK_LENGTH: u32 = 5 * 1024 * 1024;
/// Normal dispatch gets 75% of the block.
pub const NORMAL_DISPATCH_RATIO: sp_runtime::Perbill = sp_runtime::Perbill::from_percent(75);

/// Aura slot duration, in milliseconds. ADR-0008 asks for ≤ 6 s blocks.
pub const MILLISECS_PER_BLOCK: u64 = 6_000;
/// What the timestamp inherent considers the minimum gap between blocks.
pub const MINIMUM_PERIOD: u64 = MILLISECS_PER_BLOCK / 2;

parameter_types! {
    /// Block hash history the runtime keeps.
    pub const BlockHashCount: u32 = 250;
    /// Maximum block weight and length.
    pub RuntimeBlockWeights: frame_system::limits::BlockWeights =
        frame_system::limits::BlockWeights::with_sensible_defaults(
            MAXIMUM_BLOCK_WEIGHT,
            NORMAL_DISPATCH_RATIO,
        );
    /// Maximum encoded block length: bounded, with the normal-class ratio applied.
    pub RuntimeBlockLength: frame_system::limits::BlockLength =
        frame_system::limits::BlockLength::builder()
            .max_length(MAXIMUM_BLOCK_LENGTH)
            .normal_ratio(MAXIMUM_BLOCK_LENGTH, NORMAL_DISPATCH_RATIO)
            .build();
    /// Smallest balance an account may hold, in nano.
    pub const ExistentialDeposit: u128 = 1_000;
    /// Maximum authorities Aura will accept: the genesis five plus room to grow.
    pub const MaxAuthorities: u32 = 32;
    /// Aura's slot duration, in milliseconds.
    pub const AuraSlotDuration: u64 = MILLISECS_PER_BLOCK;
    /// Weight of a balance transfer outside of an extrinsic.
    pub const DbWeight: frame_support::weights::constants::RocksDbWeight =
        frame_support::weights::constants::RocksDbWeight;
}
