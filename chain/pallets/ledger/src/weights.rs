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

/// Weight of `send_message`: two transfers, one read, one write.
pub fn send_message() -> Weight {
    weight(READ + WRITE + TRANSFER * 2, 2)
}

/// Weight of `record_storage_write`: one transfer, one read, one write.
pub fn record_storage_write() -> Weight {
    weight(READ + WRITE + TRANSFER, 2)
}

/// Weight of `register_tombstone`: one read, two writes.
pub fn register_tombstone() -> Weight {
    weight(READ * 2 + WRITE * 2, 4)
}

/// Weight of `refund_escrow`: one read, one write, one transfer.
pub fn refund_escrow() -> Weight {
    weight(READ + WRITE + TRANSFER, 2)
}
