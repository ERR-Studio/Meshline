//! # Meshline chain runtime
//!
//! The incentive chain of `docs/PROPOSAL.md` §「激励层」 and §「初始 coin 发行」, assembled from the
//! three Meshline pallets plus the FRAME essentials. It runs Aura authoring; the validator set is
//! the genesis PoA list that ADR-0008 §部署 asks for, and the move to nominated PoS is a later
//! upgrade, not a compile-time switch.
//!
//! Everything economic is on-chain state: the price list, the verification rules and the treasury
//! policy are storage items with genesis defaults from the ratified ADRs.

#![cfg_attr(not(feature = "std"), no_std)]

extern crate alloc;

pub mod apis;
pub mod configs;
pub mod constants;

pub use apis::RUNTIME_API_VERSIONS;
pub use configs::*;
pub use constants::*;

use alloc::borrow::Cow;

use sp_runtime::{
    generic,
    traits::{BlakeTwo256, IdentifyAccount, Verify},
    MultiAddress, MultiSignature,
};
use sp_version::RuntimeVersion;

pub use frame_system::Call as SystemCall;
pub use pallet_balances::Call as BalancesCall;
pub use pallet_contribution::Call as ContributionCall;
pub use pallet_foundation_treasury::Call as TreasuryCall;
pub use pallet_meshline_ledger::Call as LedgerCall;

/// The address format this chain signs with.
pub type Address = MultiAddress<AccountId, ()>;
/// Ed25519 by default, signed through the standard multi-signature wrapper.
pub type Signature = MultiSignature;
/// Account identifier: the blake2-256 hash of the signing public key.
pub type AccountId = <<Signature as Verify>::Signer as IdentifyAccount>::AccountId;
/// Block number.
pub type BlockNumber = u32;
/// Chain balance, in nano.
pub type Balance = u128;
/// Block header type.
pub type Header = generic::Header<BlockNumber, BlakeTwo256>;
/// The block type.
pub type Block = generic::Block<Header, UncheckedExtrinsic>;
/// The unsigned extrinsic type.
pub type UncheckedExtrinsic =
    generic::UncheckedExtrinsic<Address, RuntimeCall, Signature, SignedExtra>;
/// The signed-extension tuple every extrinsic carries.
pub type SignedExtra = (
    frame_system::CheckNonZeroSender<Runtime>,
    frame_system::CheckSpecVersion<Runtime>,
    frame_system::CheckTxVersion<Runtime>,
    frame_system::CheckGenesis<Runtime>,
    frame_system::CheckEra<Runtime>,
    frame_system::CheckNonce<Runtime>,
    frame_system::CheckWeight<Runtime>,
    pallet_transaction_payment::ChargeTransactionPayment<Runtime>,
);
/// The extrinsic type the executive executes.
pub type SignedPayload = generic::SignedPayload<RuntimeCall, SignedExtra>;
/// The block-with-block-number type the executive needs.
pub type Migrations = ();

/// Version of the chain's runtime interface.
#[sp_version::runtime_version]
pub const VERSION: RuntimeVersion = RuntimeVersion {
    spec_name: Cow::Borrowed("meshline-chain"),
    impl_name: Cow::Borrowed("meshline-chain-node"),
    authoring_version: 1,
    spec_version: 1,
    impl_version: 0,
    apis: RUNTIME_API_VERSIONS,
    transaction_version: 0,
    system_version: 1,
};

// The runtime enum itself is a macro declaration; its documentation lives on the crate and on
// each pallet, and `missing_docs` is allowed only for the generated runtime surface.
#[allow(missing_docs)]
mod composed {
    use alloc::vec::Vec;

    use super::*;

    frame_support::construct_runtime!(
        pub enum Runtime {
            System: frame_system = 0,
            Timestamp: pallet_timestamp = 1,
            Balances: pallet_balances = 2,
            TransactionPayment: pallet_transaction_payment = 3,
            Aura: pallet_aura = 4,
            Ledger: pallet_meshline_ledger = 10,
            Contribution: pallet_contribution = 11,
            Treasury: pallet_foundation_treasury = 12,
        }
    );

    /// Inherent extrinsics a block must carry, collected from the pallets that declare them.
    ///
    /// Lives beside `construct_runtime!` because the trait it uses is generated there and is
    /// private to this module.
    pub fn inherent_extrinsics(
        data: sp_inherents::InherentData,
    ) -> alloc::vec::Vec<<Block as sp_runtime::traits::Block>::Extrinsic> {
        InherentDataExt::create_extrinsics(&data)
    }

    /// Check that a block's inherents are valid for `data`.
    pub fn check_inherents(
        block: <Block as sp_runtime::traits::Block>::LazyBlock,
        data: sp_inherents::InherentData,
    ) -> sp_inherents::CheckInherentsResult {
        InherentDataExt::check_extrinsics(&data, &block)
    }
}

pub use composed::*;

/// The executive: FRAME's dispatcher and the migration runner.
pub type Executive = frame_executive::Executive<
    Runtime,
    Block,
    frame_system::ChainContext<Runtime>,
    Runtime,
    AllPalletsWithSystem,
    Migrations,
>;

#[cfg(test)]
mod genesis_tests {
    //! Genesis wiring: the supply split, the parameters, and the accounts they land in.

    use frame_support::traits::fungible::Inspect;
    use sp_runtime::BuildStorage;

    use super::*;
    use meshline_chain_primitives::{TreasuryConfig, NANO_PER_COIN};

    fn signers() -> alloc::vec::Vec<AccountId> {
        (1u8..=5).map(|i| AccountId::new([i; 32])).collect()
    }

    #[test]
    fn genesis_mints_the_fixed_supply_into_the_two_pots() {
        let mut genesis = RuntimeGenesisConfig::default();
        genesis.treasury.signers = signers();
        genesis.treasury.threshold = 3;
        let storage = genesis.build_storage().expect("genesis builds");
        sp_io::TestExternalities::new(storage).execute_with(|| {
            let policy = TreasuryConfig::ratified();
            let issuance =
                <pallet_balances::Pallet<Runtime> as Inspect<AccountId>>::total_issuance();
            assert_eq!(
                issuance, policy.total_supply,
                "genesis mints exactly 1e9 Coin"
            );
            assert_eq!(
                <pallet_balances::Pallet<Runtime> as Inspect<AccountId>>::balance(
                    &configs::TreasuryAccount::get()
                ),
                policy.premine()
            );
            assert_eq!(
                <pallet_balances::Pallet<Runtime> as Inspect<AccountId>>::balance(
                    &configs::RewardPool::get()
                ),
                policy.reward_pool()
            );
            assert_eq!(policy.premine(), 300_000_000 * NANO_PER_COIN);
        });
    }

    #[test]
    fn genesis_installs_the_ratified_parameters() {
        let mut genesis = RuntimeGenesisConfig::default();
        genesis.treasury.signers = signers();
        let storage = genesis.build_storage().expect("genesis builds");
        sp_io::TestExternalities::new(storage).execute_with(|| {
            let economy = pallet_meshline_ledger::Economy::<Runtime>::get();
            assert_eq!(
                economy,
                meshline_chain_primitives::EconomyConfig::ratified()
            );
            assert_eq!(pallet_contribution::Rules::<Runtime>::get().pdp_samples, 8);
            assert_eq!(
                pallet_foundation_treasury::Policy::<Runtime>::get(),
                TreasuryConfig::ratified()
            );
            assert_eq!(
                pallet_foundation_treasury::Signers::<Runtime>::get().len(),
                5
            );
            assert_eq!(pallet_foundation_treasury::Threshold::<Runtime>::get(), 3);
        });
    }

    #[test]
    fn the_runtime_has_one_ledger_and_one_treasury_account() {
        assert_ne!(configs::RewardPool::get(), configs::TreasuryAccount::get());
        assert_eq!(
            configs::TreasuryAccount::get(),
            pallet_foundation_treasury::Pallet::<Runtime>::account()
        );
    }
}
