// SPDX-License-Identifier: GPL-3.0-or-later
//! Hand-tuned weights, conservative and pending benchmarking.
//!
//! Each is expressed in the storage touches its extrinsic can make, so the bound is obviously
//! related to the code rather than to a number nobody can re-derive.

use frame_support::weights::Weight;

/// 25 µs per storage read, 100 µs per write, 200 µs per balance transfer, 1 KiB proof each.
const READ: u64 = 25_000_000;
const WRITE: u64 = 100_000_000;
const TRANSFER: u64 = 200_000_000;
const VERIFY: u64 = 60_000_000;

fn weight(ref_time: u64, entries: u64) -> Weight {
    Weight::from_parts(ref_time, entries * 1_024)
}

/// Bonding, unbonding and activation: a hold, a write, one transfer for the subsidy.
pub fn bond() -> Weight {
    weight(READ * 2 + WRITE * 2 + TRANSFER * 2, 6)
}

/// Anchoring or confirming one shard: one signature or one write.
pub fn anchor() -> Weight {
    weight(VERIFY + READ + WRITE * 2, 4)
}

/// Committing a dataset: one read per shard, bounded by `MAX_SHARDS`.
pub fn commit() -> Weight {
    weight(READ * 64 + WRITE * 2, 66)
}

/// Answering a challenge: eight samples, each two path folds and two hashes per level.
pub fn proof() -> Weight {
    weight(VERIFY * 8 + READ * 4 + WRITE * 3, 16)
}

/// Settling a receipt batch: one signature per receipt, one read and one payout per receipt.
pub fn receipts() -> Weight {
    weight(VERIFY * 64 + READ * 68 + WRITE * 66 + TRANSFER * 64, 200)
}

/// Closing an epoch: bounded by the provider set.
pub fn epoch_close() -> Weight {
    weight(READ * 512 + WRITE * 512, 1_024)
}

/// Weight of paying one epoch's emission.
///
/// Per candidate entry the sweep reads, in eligibility, the revocation flag, the bond (twice, once
/// through `bond_value`), the economy, the clock, the service registration and the absence list; in
/// the capacity check, the bond again, the dataset and the settled relay bytes; and in the payout
/// loop, the bond and the economy again — eleven reads. It runs over two bounded lists of 512 that can
/// be disjoint, and pays every operator that qualifies, so the bound declares twelve reads for 1024
/// candidates and 1024 transfers, one short of the worst case in reserve.
pub fn emission() -> Weight {
    weight(READ * 512 * 12 * 2 + WRITE * 512 + TRANSFER * 1_024, 4_096)
}
