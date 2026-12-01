//! Extrinsic weights for the ledger pallet.
//!
//! **Three of the five are measured.** `send_message`, `record_storage_write` and `expire_quota`
//! come from the `frame-benchmarking` run documented in `chain/README.md` §Weights — regenerated
//! with `chain/scripts/benchmark.sh` against polkadot-sdk `2611.0.0`, 30 steps × 20 repeats on a
//! 4 vCPU cloud machine, measured 2026-12-01. The other two, `register_tombstone` and
//! `refund_escrow`, are still hand-counted upper bounds: they have no benchmark definition yet, and
//! the numbers below say so rather than dressing guesses as measurements.
//!
//! A measured weight is the analysed execution time and proof size plus the database cost of the
//! storage accesses the benchmark recorded, which is the shape a generated FRAME weight file has.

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

/// Weight of `send_message`, including the quota path.
///
/// **Measured**: 123.2 µs, 11 storage reads, 3 writes, 745 B recorded proof. The benchmark runs the
/// quota-covered charge, which is the expensive branch: it touches the quota record, the pool
/// balance, the treasury's release window and its redemption counters on top of the payer's fee and
/// the escrow transfer.
pub fn send_message() -> Weight {
    measured(123_200_000, 11, 3, 745)
}

/// Weight of `record_storage_write`, including the quota path.
///
/// **Measured**: 78.93 µs, 10 storage reads, 2 writes, 643 B recorded proof. The same quota
/// accesses as `send_message`, minus the escrow transfer.
pub fn record_storage_write() -> Weight {
    measured(78_930_000, 10, 2, 643)
}

/// Weight of `expire_quota`.
///
/// **Measured**: 16.19 µs, 2 storage reads (the quota row and the clock), 1 write, 212 B recorded
/// proof.
pub fn expire_quota() -> Weight {
    measured(16_190_000, 2, 1, 212)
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
