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

/// Weight of `send_message`, including the quota path.
///
/// A quota-covered message performs one pool transfer on top of the payer's fee and escrow transfers,
/// and it touches the quota record, the ledger's redemption total and the treasury's budget: economy,
/// the envelope check, the quota, the pool balance, the treasury's window start and policy, the
/// window's release and redemption counters, and both redemption writes. That is a dozen reads and
/// several writes, so the bound is sized for it with margin rather than for the pre-quota path.
pub fn send_message() -> Weight {
    weight(READ * 12 + WRITE * 8 + TRANSFER * 3, 24)
}

/// Weight of `record_storage_write`, including the quota path.
///
/// The same quota accesses as `send_message`, minus the escrow transfer: the rent goes from the pool
/// or the payer into the rent escrow in one transfer either way.
pub fn record_storage_write() -> Weight {
    weight(READ * 12 + WRITE * 8 + TRANSFER * 2, 24)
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
