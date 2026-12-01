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
/// and it touches the quota record, the ledger's redemption total and the treasury's budget. Counted
/// access by access on the worst case — a charge that also crosses a 30-day window boundary, so the
/// budget rolls — that is: economy, the envelope check, the clock, the quota, the pool balance, the
/// treasury's window start, policy, release and redemption counters, the roll's own writes, both
/// redemption counters' reads and writes, the clock again for the escrow's open time, and two event
/// appends. Fifteen reads, ten writes, three transfers; the bound is set above that.
pub fn send_message() -> Weight {
    weight(READ * 16 + WRITE * 10 + TRANSFER * 3, 28)
}

/// Weight of `record_storage_write`, including the quota path.
///
/// The same quota accesses as `send_message`, minus the escrow transfer and the escrow's open-time
/// clock read: the rent goes from the pool or the payer into the rent escrow in one transfer either
/// way. Fourteen reads, ten writes on the boundary case; the bound is set above that.
pub fn record_storage_write() -> Weight {
    weight(READ * 15 + WRITE * 10 + TRANSFER * 2, 26)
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
