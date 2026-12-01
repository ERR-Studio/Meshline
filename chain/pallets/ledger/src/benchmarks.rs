// SPDX-License-Identifier: GPL-3.0-or-later
//! `frame-benchmarking` definitions for the ledger's charge extrinsics.
//!
//! Each definition measures the path the extrinsic actually takes today. For `send_message` and
//! `record_storage_write` the setup grants a quota and funds the pool, so the charge asks the
//! treasury for headroom exactly as it does in production — but the treasury releases nothing
//! before its first monthly window, so the headroom is zero at genesis and the fee falls back to
//! the payer. The benchmark therefore measures the fee-from-payer branch; `weights.rs`
//! `quota_covered_allowance` carries the counted difference for the branch where a quota does pay,
//! which no benchmark can reach without a dependency cycle (the treasury depends on this pallet).
//!
//! `expire_quota` cannot be measured by waiting out `quota_validity_secs`, and `T::Time` is a read
//! clock with no setter, so the setup advances the timestamp pallet's clock past a short validity
//! window instead. The measured dispatch is the real `expire_quota` call.

use frame_benchmarking::v1::{account, benchmarks, whitelisted_caller};
use frame_support::traits::{fungible::Mutate, Get};
use frame_system::RawOrigin;
use meshline_chain_primitives::{EconomyConfig, NANO_PER_COIN};

use crate::{Call, Config, Economy, Messages, Pallet, Quotas, Rents};

/// Balance every benchmark caller starts with: enough for any charge the price list can produce.
const FUNDING: u128 = 1_000 * NANO_PER_COIN;
/// Ciphertext size the message benchmark charges for: one 4 KiB envelope.
const CIPHERTEXT_LEN: u32 = 4_096;
/// Storage the write benchmark pre-pays rent for: one GiB for 30 days.
const STORAGE_BYTES: u64 = 1_073_741_824;
const STORAGE_DAYS: u32 = 30;
/// Clock the quota benchmark starts at, in milliseconds. Small enough for any `Moment` that is at
/// least 32 bits wide, late enough that "now" is never the epoch.
const CLOCK_START_MS: u32 = 1_000_000;
/// Short quota window the expire benchmark uses, in seconds.
const SHORT_VALIDITY_SECS: u64 = 1;

benchmarks! {
    where_clause { where T: pallet_timestamp::Config }

    send_message {
        let caller: T::AccountId = whitelisted_caller();
        T::Currency::mint_into(&caller, FUNDING).map_err(|_| "funding the caller failed")?;
        // A quota and a funded pool, so `spend_quota` runs its real path: the pool balance, the
        // treasury's headroom and the quota row are all touched, and the fee comes out of the pool
        // whenever the treasury has headroom.
        let pool = T::QuotaPool::get();
        T::Currency::mint_into(&pool, FUNDING).map_err(|_| "funding the quota pool failed")?;
        Pallet::<T>::grant_quota(&caller, NANO_PER_COIN / 2)
            .map_err(|_| "granting the quota failed")?;
    }: _(
        RawOrigin::Signed(caller.clone()),
        [7u8; 32],
        [9u8; 32],
        CIPHERTEXT_LEN,
        3u8,
        7u32
    )
    verify {
        assert!(Messages::<T>::contains_key([7u8; 32]));
    }

    record_storage_write {
        let caller: T::AccountId = whitelisted_caller();
        T::Currency::mint_into(&caller, FUNDING).map_err(|_| "funding the caller failed")?;
        let pool = T::QuotaPool::get();
        T::Currency::mint_into(&pool, FUNDING).map_err(|_| "funding the quota pool failed")?;
        Pallet::<T>::grant_quota(&caller, NANO_PER_COIN / 2)
            .map_err(|_| "granting the quota failed")?;
    }: _(
        RawOrigin::Signed(caller.clone()),
        [11u8; 32],
        STORAGE_BYTES,
        STORAGE_DAYS
    )
    verify {
        assert!(Rents::<T>::contains_key([11u8; 32]));
    }

    expire_quota {
        let caller: T::AccountId = whitelisted_caller();
        let holder: T::AccountId = account("quota_holder", 0, 0);
        // A one-second validity window, entered before the clock starts, so the row is lapsed by
        // the time the extrinsic runs without making the benchmark wait.
        Economy::<T>::put(EconomyConfig {
            quota_validity_secs: SHORT_VALIDITY_SECS,
            ..EconomyConfig::ratified()
        });
        pallet_timestamp::Pallet::<T>::set_timestamp(CLOCK_START_MS.into());
        Pallet::<T>::grant_quota(&holder, NANO_PER_COIN / 2)
            .map_err(|_| "granting the quota failed")?;
        let lapsed_at = CLOCK_START_MS + 5_000;
        pallet_timestamp::Pallet::<T>::set_timestamp(lapsed_at.into());
    }: _(RawOrigin::Signed(caller), holder.clone())
    verify {
        assert!(Quotas::<T>::get(&holder).is_none());
    }

    impl_benchmark_test_suite!(
        Pallet,
        crate::mock::new_test_ext(&[], FUNDING),
        crate::mock::Test
    );
}
