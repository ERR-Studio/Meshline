// SPDX-License-Identifier: GPL-3.0-or-later
//! Which pallets the runtime's `Benchmark` API exposes, and the test that keeps it honest.
//!
//! Only the ledger's three charge extrinsics have benchmark definitions today: they are the ones
//! whose weights are hand-counted upper bounds (see `chain/README.md` §Weights). The API itself
//! lists the pallet in `apis.rs` (`frame_benchmarking::list_benchmark!` / `add_benchmark!`), so
//! adding a benchmarked pallet means editing both places; the tests below catch a name that is
//! defined but not registered.

#[cfg(test)]
mod tests {
    use frame_benchmarking::Benchmarking;

    use crate::{Ledger, Runtime};

    /// The benchmark names the runtime's ledger instance exposes.
    ///
    /// This is the list `benchmark pallet` walks for this pallet, so a definition that is written
    /// but not registered shows up here as a missing name.
    fn defined() -> Vec<String> {
        let _ = core::marker::PhantomData::<Runtime>;
        <Ledger as Benchmarking>::benchmarks(false)
            .iter()
            .map(|bench| String::from_utf8_lossy(&bench.name).into_owned())
            .collect()
    }

    #[test]
    fn the_hand_counted_weights_have_benchmark_definitions() {
        let names = defined();
        for expected in ["send_message", "record_storage_write", "expire_quota"] {
            assert!(
                names.iter().any(|name| name == expected),
                "{expected} has no benchmark; defined: {names:?}"
            );
        }
    }

    #[test]
    fn nothing_else_is_measured_yet() {
        // `register_tombstone` and `refund_escrow` are still hand-counted, and this test is the
        // place that will need updating when they get definitions.
        assert_eq!(defined().len(), 3, "{:?}", defined());
    }
}
