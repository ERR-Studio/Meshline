// SPDX-License-Identifier: GPL-3.0-or-later
//! FRAME configuration for every pallet the runtime carries.
//!
//! The two `parameter_types!` blocks below are the only place the chain picks an *address*: the
//! escrow account, the reward pool, and the treasury. Amounts and windows are not here; they are
//! on-chain parameters with genesis defaults from the ratified ADRs.

use frame_support::{
    derive_impl, parameter_types,
    traits::{ConstBool, ConstU32, ConstU64, ConstU8},
    PalletId,
};

use crate::*;
use sp_runtime::traits::AccountIdConversion;

parameter_types! {
    /// Where the ledger parks funds that belong to open escrows.
    pub const LedgerId: PalletId = PalletId(*b"mshlldgr");
    /// The foundation treasury's own account.
    pub const TreasuryId: PalletId = PalletId(*b"mshltres");
    /// Account that receives message fees and the contribution reward share: the pool that pays
    /// validators and verified contributors (ADR-0003 §2).
    pub RewardPool: AccountId = AccountIdConversion::into_account_truncating(&PalletId(*b"mshlpool"));
    /// Where slashed bonds go.
    pub TreasuryAccount: AccountId = AccountIdConversion::into_account_truncating(&PalletId(*b"mshltres"));
    /// Where the block producers' 15% slice of each epoch's emission lands (ADR-0003 §2).
    pub ValidatorPoolAccount: AccountId = AccountIdConversion::into_account_truncating(&PalletId(*b"mshlvald"));
    /// The treasury's quota pool: it backs activation fee quotas (ADR-0002 §4 rule 4) and pays
    /// operators directly when a new identity spends its quota.
    pub QuotaPoolAccount: AccountId = AccountIdConversion::into_account_truncating(&PalletId(*b"mshlqtap"));
    /// The runtime version, exposed to `frame_system` for upgrades and for the metadata.
    pub RuntimeVersionValue: sp_version::RuntimeVersion = VERSION;
}

#[derive_impl(frame_system::config_preludes::SolochainDefaultConfig)]
impl frame_system::Config for Runtime {
    type Block = Block;
    type AccountData = pallet_balances::AccountData<Balance>;
    type Version = RuntimeVersionValue;
    type RuntimeEvent = RuntimeEvent;
    type RuntimeOrigin = RuntimeOrigin;
    type RuntimeCall = RuntimeCall;
}

#[derive_impl(pallet_timestamp::config_preludes::TestDefaultConfig)]
impl pallet_timestamp::Config for Runtime {
    type Moment = u64;
    type MinimumPeriod = ConstU64<MINIMUM_PERIOD>;
}

impl pallet_balances::Config for Runtime {
    type RuntimeEvent = RuntimeEvent;
    type Balance = Balance;
    type DustRemoval = ();
    type ExistentialDeposit = crate::ExistentialDeposit;
    type AccountStore = System;
    type WeightInfo = ();
    type MaxLocks = ConstU32<64>;
    type MaxReserves = ConstU32<16>;
    type ReserveIdentifier = [u8; 8];
    type RuntimeHoldReason = RuntimeHoldReason;
    type RuntimeFreezeReason = RuntimeFreezeReason;
    type DoneSlashHandler = ();
}

#[derive_impl(pallet_transaction_payment::config_preludes::TestDefaultConfig)]
impl pallet_transaction_payment::Config for Runtime {
    type OnChargeTransaction = pallet_transaction_payment::FungibleAdapter<Balances, ()>;
    type OperationalFeeMultiplier = ConstU8<5>;
    type WeightToFee = frame_support::weights::IdentityFee<Balance>;
    type LengthToFee = frame_support::weights::IdentityFee<Balance>;
}

impl pallet_aura::Config for Runtime {
    type AuthorityId = sp_consensus_aura::sr25519::AuthorityId;
    type MaxAuthorities = ConstU32<32>;
    type DisabledValidators = ();
    type AllowMultipleBlocksPerSlot = ConstBool<false>;
    type SlotDuration = AuraSlotDuration;
}

/// Finality. The authority set is the genesis PoA list, like Aura's: there is no session pallet to
/// rotate it, and equivocation reporting is disabled (`KeyOwnerProof = Void`, a no-op report
/// system), so a GRANDPA equivocation on this chain is handled by governance rather than slashing.
/// That is the ADR-0008 §部署 stance: PoA validation until the move to nominated PoS.
impl pallet_grandpa::Config for Runtime {
    type RuntimeEvent = RuntimeEvent;
    type WeightInfo = ();
    type MaxAuthorities = ConstU32<32>;
    type MaxNominators = ConstU32<0>;
    type MaxSetIdSessionEntries = ConstU64<0>;
    type KeyOwnerProof = sp_core::Void;
    type EquivocationReportSystem = ();
}

impl pallet_meshline_ledger::Config for Runtime {
    type Currency = Balances;
    type Time = Timestamp;
    type PalletId = LedgerId;
    type FeeSink = RewardPool;
    type QuotaPool = QuotaPoolAccount;
    type QuotaBudget = Treasury;
}

impl pallet_contribution::Config for Runtime {
    type Currency = Balances;
    type Time = Timestamp;
    type Economy = Ledger;
    type Ledger = Ledger;
    type TreasuryAccount = TreasuryAccount;
    type Quota = Ledger;
    type RewardPool = RewardPool;
    type ValidatorPool = ValidatorPoolAccount;
    type RuntimeHoldReason = RuntimeHoldReason;
}

impl pallet_foundation_treasury::Config for Runtime {
    type Currency = Balances;
    type Time = Timestamp;
    type PalletId = TreasuryId;
    type RewardPool = RewardPool;
}
