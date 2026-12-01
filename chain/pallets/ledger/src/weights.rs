// SPDX-License-Identifier: GPL-3.0-or-later
//! Extrinsic weights for the ledger pallet.
//!
//! **Three of the five are measured.** `send_message`, `record_storage_write` and `expire_quota`
//! come from the `frame-benchmarking` run documented in `chain/README.md` §Weights — regenerated
//! with `chain/scripts/benchmark.sh` against polkadot-sdk `2611.0.0`, 30 steps × 20 repeats on a
//! 4 vCPU cloud machine, measured 2026-12-01. The other two, `register_tombstone` and
//! `refund_escrow`, are still hand-counted upper bounds: they have no benchmark definition yet, and
//! the numbers below say so rather than dressing guesses as measurements.
//!
//! A measured weight is the analysed execution time plus the proof size the CLI *calculated* from
//! the benchmark's storage accesses, plus the database cost of those accesses — the shape a
//! generated FRAME weight file has. The calculated size is the bound, not the recorded one: the
//! recorded size is what the benchmark happened to touch, and the calculated figure rounds every
//! accessed item up to its maximum encoded length.

use frame_support::weights::{constants::RocksDbWeight, Weight};

/// 25 µs per storage read, for the two extrinsics that are still hand-counted.
const READ: u64 = 25_000_000;
/// 100 µs per storage write, for the two extrinsics that are still hand-counted.
const WRITE: u64 = 100_000_000;
/// 200 µs per balance transfer, for the two extrinsics that are still hand-counted.
const TRANSFER: u64 = 200_000_000;

fn hand_counted(ref_time: u64, entries: u64) -> Weight {
    Weight::from_parts(ref_time, entries * 1_024)
}

fn measured(ref_time: u64, reads: u64, writes: u64, proof_size: u64) -> Weight {
    Weight::from_parts(ref_time, proof_size)
        .saturating_add(RocksDbWeight::get().reads(reads))
        .saturating_add(RocksDbWeight::get().writes(writes))
}

/// What a charge costs when an activation quota covers it, over what the benchmark measured.
///
/// The benchmark cannot reach this branch. `T::QuotaBudget::quota_headroom()` is
/// `ReleasedThisWindow * quota_pool_bp / 10_000 - QuotaRedeemedThisWindow`, and the treasury
/// releases nothing before its first monthly window has passed, so at genesis the headroom is zero
/// and `spend_quota` pays nothing even with a quota granted — the benchmark's `Quotas` access shows
/// up as a read with no write. The treasury also depends on this crate, so the ledger benchmark
/// cannot seed the release window without a dependency cycle.
///
/// So the difference is counted by hand, item by item, from `quota::spend_quota`: the pool balance
/// is read and the pool account written by the transfer the quota now makes on top of the payer's
/// own, `Quotas` gains the write it does not do today, the treasury's redemption counter gains its
/// write, and `Ledger::QuotaRedeemed` (a `u128`, 511 bytes with its key) is read and written. Two
/// reads and four writes, plus 700 B of proof for the counter and the event.
///
/// This is an allowance, not a measurement, and it goes away when the treasury exposes a
/// benchmark-only way to seed `ReleasedThisWindow`; see `chain/README.md` §Weights.
fn quota_covered_allowance() -> Weight {
    Weight::from_parts(0, 700)
        .saturating_add(RocksDbWeight::get().reads(2))
        .saturating_add(RocksDbWeight::get().writes(4))
}

/// Weight of `send_message`: the measured charge, plus the quota-covered allowance.
///
/// **Measured**: 122.06 µs, 11 storage reads, 3 writes, 8 799 B calculated proof.
pub fn send_message() -> Weight {
    measured(122_060_000, 11, 3, 8_799).saturating_add(quota_covered_allowance())
}

/// Weight of `record_storage_write`: the measured rent charge, plus the same quota allowance.
///
/// **Measured**: 77.56 µs, 10 storage reads, 2 writes, 6 196 B calculated proof.
pub fn record_storage_write() -> Weight {
    measured(77_560_000, 10, 2, 6_196).saturating_add(quota_covered_allowance())
}

/// Weight of `expire_quota`. No quota is spent on this path, so there is no allowance to add.
///
/// **Measured**: 16.16 µs, 2 storage reads (the quota row and the clock), 1 write, 3 553 B
/// calculated proof.
pub fn expire_quota() -> Weight {
    measured(16_160_000, 2, 1, 3_553)
}

/// Weight of `register_tombstone`: one read, two writes.
///
/// **Hand-counted**, not measured: no benchmark definition yet.
pub fn register_tombstone() -> Weight {
    hand_counted(READ * 2 + WRITE * 2, 4)
}

/// Weight of `refund_escrow`: one read, one write, one transfer.
///
/// **Hand-counted**, not measured: no benchmark definition yet.
pub fn refund_escrow() -> Weight {
    hand_counted(READ + WRITE + TRANSFER, 2)
}
