// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared `no_std` building blocks for the Meshline incentive chain.
//!
//! Everything the runtime must verify cryptographically, and every adjustable economic number,
//! lives here so the pallets and the client can share one definition:
//!
//! - [`hash`] and [`merkle`] implement the Merkle-PDP hashing of ADR-0007 §2.
//! - [`pdp`] derives the per-epoch challenge seed from a block hash (ADR-0007 §2).
//! - [`receipt`] defines the relay and custody receipt leaves (ADR-0007 §3, §4).
//! - [`config`] holds the one documented config type per policy area (ADR-0002, ADR-0003).
//! - [`treasury`] implements the foundation release curve as a pure function (ADR-0003 §3).

#![cfg_attr(not(feature = "std"), no_std)]

extern crate alloc;

pub mod config;
pub mod emission;
pub mod hash;
pub mod merkle;
pub mod pdp;
pub mod receipt;
pub mod treasury;

pub use config::EmissionConfig;
pub use config::{
    AbsencePenalty, ContributionRules, EconomyConfig, EconomyProvider, PurposeTag, TreasuryConfig,
    BYTES_PER_GIB, BYTES_PER_KIB, BYTES_PER_MIB, NANO_PER_COIN, SECONDS_PER_DAY,
};
pub use emission::{curve_total, epoch_emission};
pub use hash::{hash_parts, leaf_hash, node_hash, Hash};
pub use merkle::{chunk_root, compute_root, merkle_root, sibling_path, verify_path};
pub use pdp::{challenge_seed, samples, verify_sample, Sample};
pub use treasury::{
    cumulative_release, monthly_allowance, phase_at, purpose_allowed, remaining_schedule,
    TreasuryPhase,
};
