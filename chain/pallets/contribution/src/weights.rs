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
/// Per reward-provider entry: the bond, the service clock, the dataset, the settled relay bytes and
/// the absence list (five reads), plus a transfer for each operator that is paid. All of it runs for
/// up to `MAX_PROVIDERS` entries, so the bound covers five reads each and a full set of transfers
/// rather than one read and sixty-four.
pub fn emission() -> Weight {
    weight(READ * 512 * 5 + WRITE * 512 + TRANSFER * 512, 2_048)
}
