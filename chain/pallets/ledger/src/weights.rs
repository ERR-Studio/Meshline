//! Hand-tuned extrinsic weights for the ledger pallet.
//!
//! These are conservative upper bounds, not benchmark output: P6 ships pallet behaviour and tests,
//! and `frame-benchmarking` runs (which would replace these numbers with measured ones) are a
//! follow-up. Every value counts its storage reads, writes and one balance transfer.

use frame_support::weights::Weight;

/// 25 µs per storage read, 100 µs per write, 200 µs per balance transfer, 1 KiB proof each.
const READ: u64 = 25_000_000;
const WRITE: u64 = 100_000_000;
const TRANSFER: u64 = 200_000_000;

fn weight(ref_time: u64, entries: u64) -> Weight {
    Weight::from_parts(ref_time, entries * 1_024)
}

/// Weight of `send_message`: up to three transfers, one read, one write.
///
/// The third transfer is the quota path: when an activation quota pays the fee, the Coin moves from
/// the pool to the fee sink *and* the payer still funds the escrow. The extra reads and writes are
/// the quota record and the redemption counter.
pub fn send_message() -> Weight {
    weight(READ * 2 + WRITE * 2 + TRANSFER * 3, 4)
}

/// Weight of `record_storage_write`: up to two transfers, one read, one write.
///
/// Same reasoning: a quota-backed rent adds the pool transfer and the quota bookkeeping.
pub fn record_storage_write() -> Weight {
    weight(READ * 2 + WRITE * 2 + TRANSFER * 2, 4)
}

/// Weight of `expire_quota`: one read, one write, no transfer.
pub fn expire_quota() -> Weight {
    weight(READ + WRITE, 2)
}

/// Weight of `register_tombstone`: one read, two writes.
pub fn register_tombstone() -> Weight {
    weight(READ * 2 + WRITE * 2, 4)
}

/// Weight of `refund_escrow`: one read, one write, one transfer.
pub fn refund_escrow() -> Weight {
    weight(READ + WRITE + TRANSFER, 2)
}
