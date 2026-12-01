// SPDX-License-Identifier: GPL-3.0-or-later
//! Mock runtime for the treasury: system, timestamp, balances, treasury.

use frame_support::{derive_impl, parameter_types, traits::ConstU32, PalletId};
use sp_runtime::BuildStorage;

pub type AccountId = u64;
pub type Block = frame_system::mocking::MockBlock<Test>;

frame_support::construct_runtime!(
    pub enum Test {
        System: frame_system,
        Timestamp: pallet_timestamp,
        Balances: pallet_balances,
        Treasury: crate,
    }
);

parameter_types! {
    pub const ExistentialDeposit: u128 = 1;
    pub const MinimumPeriod: u64 = 1_000;
    /// Account that receives the contribution reward share.
    pub RewardPool: AccountId = 8_888;
    pub const TreasuryId: PalletId = PalletId(*b"mshltres");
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

impl crate::Config for Test {
    type Currency = Balances;
    type Time = Timestamp;
    type PalletId = TreasuryId;
    type RewardPool = RewardPool;
}

/// Start of the mock chain.
pub const GENESIS_MILLIS: u64 = 1_700_000_000_000;
/// Seconds in a treasury month.
pub const MONTH_SECS: u64 = 30 * 86_400;

/// The genesis foundation signers: five keys, three of which must agree.
pub const SIGNERS: [AccountId; 5] = [1, 2, 3, 4, 5];

/// The genesis the tests run with: ratified policy, five signers, three of them required.
fn genesis_config() -> crate::GenesisConfig<Test> {
    let mut genesis = crate::GenesisConfig::<Test>::default();
    genesis.signers = SIGNERS.to_vec();
    genesis.threshold = 3;
    genesis.started_at = GENESIS_MILLIS / 1_000;
    genesis
}

/// Build the test externalities with the ratified genesis.
#[allow(clippy::let_and_return)]
pub fn new_test_ext() -> sp_io::TestExternalities {
    let mut storage = frame_system::GenesisConfig::<Test>::default()
        .build_storage()
        .expect("system genesis builds");
    pallet_balances::GenesisConfig::<Test> {
        balances: alloc::vec![],
        dev_accounts: None,
    }
    .assimilate_storage(&mut storage)
    .expect("pallet genesis assimilates");
    // The treasury mints after balances has written its own genesis, so the premine is not
    // overwritten by an empty balance list.
    genesis_config()
        .assimilate_storage(&mut storage)
        .expect("genesis assimilates");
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
