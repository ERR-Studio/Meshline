// SPDX-License-Identifier: GPL-3.0-or-later
//! Minimal mock runtime for the ledger pallet: system, timestamp, balances, ledger.

use frame_support::{derive_impl, parameter_types, traits::ConstU32, PalletId};
use sp_runtime::BuildStorage;

pub type AccountId = u64;
pub type Block = frame_system::mocking::MockBlock<Test>;

frame_support::construct_runtime!(
    pub enum Test {
        System: frame_system,
        Timestamp: pallet_timestamp,
        Balances: pallet_balances,
        Ledger: crate,
    }
);

parameter_types! {
    pub const ExistentialDeposit: u128 = 1_000;
    pub const MinimumPeriod: u64 = 1_000;
    /// The reward pool message fees land in.
    pub FeePool: AccountId = 9_999;
    /// Where the ledger parks escrowed funds.
    pub const LedgerPalletId: PalletId = PalletId(*b"mshlldgr");
    /// The treasury's quota pool, held by the mock treasury in real use.
    pub QuotaPool: AccountId = 7_778;
}

#[derive_impl(frame_system::config_preludes::TestDefaultConfig)]
impl frame_system::Config for Test {
    type Block = Block;
    type AccountData = pallet_balances::AccountData<u128>;
}

#[derive_impl(pallet_timestamp::config_preludes::TestDefaultConfig)]
impl pallet_timestamp::Config for Test {
    type Moment = u64;
    type MinimumPeriod = MinimumPeriod;
}

#[derive_impl(pallet_balances::config_preludes::TestDefaultConfig)]
impl pallet_balances::Config for Test {
    type Balance = u128;
    type ExistentialDeposit = ExistentialDeposit;
    type AccountStore = System;
    type RuntimeHoldReason = ();
    type RuntimeFreezeReason = ();
    type MaxLocks = ConstU32<4>;
    type MaxReserves = ConstU32<4>;
    type DustRemoval = ();
}

/// A stand-in for the treasury's monthly budget. Generous by default so quota tests are about the
/// quota; a test that is about the ceiling sets `HEADROOM` first.
pub struct MockQuotaBudget;

thread_local! {
    /// Per-test budget ceiling, in nano.
    pub static HEADROOM: core::cell::Cell<u128> = const { core::cell::Cell::new(u128::MAX) };
}

impl crate::quota::QuotaBudget for MockQuotaBudget {
    fn quota_headroom() -> u128 {
        HEADROOM.with(core::cell::Cell::get)
    }

    fn record_quota_redemption(_amount: u128) {}
}

impl crate::Config for Test {
    type Currency = Balances;
    type Time = Timestamp;
    type PalletId = LedgerPalletId;
    type FeeSink = FeePool;
    type QuotaPool = QuotaPool;
    type QuotaBudget = MockQuotaBudget;
}

/// Start time of the mock chain: epoch 0 begins here.
pub const GENESIS_MILLIS: u64 = 1_700_000_000_000;

/// Build a test externalities with `funded` accounts holding `balance` nano each.
pub fn new_test_ext(funded: &[AccountId], balance: u128) -> sp_io::TestExternalities {
    let mut storage = frame_system::GenesisConfig::<Test>::default()
        .build_storage()
        .expect("system genesis builds");
    pallet_balances::GenesisConfig::<Test> {
        balances: funded.iter().map(|who| (*who, balance)).collect(),
        dev_accounts: None,
    }
    .assimilate_storage(&mut storage)
    .expect("pallet genesis assimilates");
    crate::GenesisConfig::<Test>::default()
        .assimilate_storage(&mut storage)
        .expect("pallet genesis assimilates");
    let mut ext = sp_io::TestExternalities::new(storage);
    ext.execute_with(|| {
        System::set_block_number(1);
        Timestamp::set_timestamp(GENESIS_MILLIS);
    });
    ext
}

/// Advance the mock clock by `seconds`.
pub fn advance(seconds: u64) {
    let now = Timestamp::get();
    Timestamp::set_timestamp(now + seconds * 1_000);
}
