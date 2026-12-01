// SPDX-License-Identifier: GPL-3.0-or-later
//! Mock runtime for the contribution pallet: system, timestamp, balances, ledger, contribution.

use frame_support::{
    derive_impl, parameter_types,
    traits::{ConstU32, OnInitialize},
    PalletId,
};
use sp_runtime::BuildStorage;

pub type AccountId = u64;
pub type Block = frame_system::mocking::MockBlock<Test>;

frame_support::construct_runtime!(
    pub enum Test {
        System: frame_system,
        Timestamp: pallet_timestamp,
        Balances: pallet_balances,
        Ledger: pallet_meshline_ledger,
        Contribution: crate,
    }
);

parameter_types! {
    pub const ExistentialDeposit: u128 = 1;
    pub const MinimumPeriod: u64 = 1_000;
    pub FeePool: AccountId = 9_999;
    pub const LedgerPalletId: PalletId = PalletId(*b"mshlldgr");
    /// The foundation treasury, funded by genesis in this mock.
    pub Treasury: AccountId = 7_777;
    /// The treasury's quota pool: funded in the tests that spend an activation quota.
    pub QuotaPool: AccountId = 7_778;
    /// The 700M contribution reward pool the emission curve pays out of.
    pub RewardPool: AccountId = 7_779;
    /// Where the block producers' 15% slice lands until authorship is wired up.
    pub ValidatorPool: AccountId = 7_780;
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
    type RuntimeHoldReason = RuntimeHoldReason;
    type RuntimeFreezeReason = RuntimeFreezeReason;
    type MaxLocks = ConstU32<4>;
    type MaxReserves = ConstU32<4>;
    type DustRemoval = ();
}

impl pallet_meshline_ledger::Config for Test {
    type Currency = Balances;
    type Time = Timestamp;
    type PalletId = LedgerPalletId;
    type FeeSink = FeePool;
    type QuotaPool = QuotaPool;
    type QuotaBudget = MockQuotaBudget;
}

impl crate::Config for Test {
    type Currency = Balances;
    type Time = Timestamp;
    type Economy = Ledger;
    type Ledger = Ledger;
    type TreasuryAccount = Treasury;
    type Quota = Ledger;
    type RewardPool = RewardPool;
    type ValidatorPool = ValidatorPool;
    type RuntimeHoldReason = RuntimeHoldReason;
}

/// The quota pool's stand-in budget: a plain per-window ceiling, like the treasury's own.
pub struct MockQuotaBudget;

impl pallet_meshline_ledger::quota::QuotaBudget for MockQuotaBudget {
    fn quota_headroom() -> u128 {
        u128::MAX
    }

    fn record_quota_redemption(_amount: u128) {}
}

/// Start of the mock chain: epoch 0 begins here.
pub const GENESIS_MILLIS: u64 = 1_700_000_000_000;
/// Seconds in a mock epoch, taken from the ratified economy defaults.
pub const EPOCH_SECS: u64 = 86_400;

/// Balance every funded account starts with: a thousand Coin.
pub const FUNDED: u128 = 1_000 * meshline_chain_primitives::NANO_PER_COIN;

/// Build the test externalities with a funded treasury and funded accounts.
pub fn new_test_ext(funded: &[AccountId]) -> sp_io::TestExternalities {
    let mut balances: Vec<(AccountId, u128)> = funded.iter().map(|who| (*who, FUNDED)).collect();
    balances.push((7_777, FUNDED));
    let mut storage = frame_system::GenesisConfig::<Test>::default()
        .build_storage()
        .expect("system genesis builds");
    pallet_balances::GenesisConfig::<Test> {
        balances,
        dev_accounts: None,
    }
    .assimilate_storage(&mut storage)
    .expect("pallet genesis assimilates");
    pallet_meshline_ledger::GenesisConfig::<Test>::default()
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
    Timestamp::set_timestamp(Timestamp::get() + seconds * 1_000);
}

/// Advance into the next epoch and run the epoch-close hook.
pub fn close_epoch() {
    advance(EPOCH_SECS);
    let block = System::block_number() + 1;
    System::set_block_number(block);
    let _ = crate::Pallet::<Test>::on_initialize(block);
}
