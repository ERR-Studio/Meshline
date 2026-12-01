// SPDX-License-Identifier: GPL-3.0-or-later
//! Hand-tuned weights, pending benchmarking.

use frame_support::weights::Weight;

const READ: u64 = 25_000_000;
const WRITE: u64 = 100_000_000;
const TRANSFER: u64 = 200_000_000;

fn weight(ref_time: u64, entries: u64) -> Weight {
    Weight::from_parts(ref_time, entries * 1_024)
}

/// Opening a proposal: a few reads, two writes, one event.
pub fn propose() -> Weight {
    weight(READ * 3 + WRITE * 3, 6)
}

/// Approving, vetoing or transitioning: two reads, two writes.
pub fn approve() -> Weight {
    weight(READ * 2 + WRITE * 2, 4)
}

/// Executing: a handful of reads, two writes, one transfer.
pub fn execute() -> Weight {
    weight(READ * 5 + WRITE * 3 + TRANSFER, 9)
}
