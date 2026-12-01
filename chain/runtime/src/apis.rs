// SPDX-License-Identifier: GPL-3.0-or-later
//! Runtime APIs the node and light clients call into.
//!
//! `impl_runtime_apis!` generates a const, a module and several items of its own, so the
//! `missing_docs` lint is allowed here: the documentation of each API is on the trait it implements.
#![allow(missing_docs)]

use alloc::vec::Vec;

use sp_api::impl_runtime_apis;
use sp_runtime::traits::Block as BlockT;

use sp_core::OpaqueMetadata;
use sp_runtime::ExtrinsicInclusionMode;

/// The benchmark macros expand in terms of the runtime's pallet alias.
#[cfg(feature = "runtime-benchmarks")]
use crate::Ledger;

use crate::{Block, Executive, Grandpa, Runtime, RuntimeGenesisConfig, VERSION};

/// The Aura authority identity the runtime exposes to clients.
pub use sp_consensus_aura::sr25519::AuthorityId as AuraId;

impl_runtime_apis! {
    impl sp_api::Core<Block> for Runtime {
        fn version() -> sp_version::RuntimeVersion {
            VERSION
        }

        fn execute_block(block: <Block as BlockT>::LazyBlock) {
            Executive::execute_block(block);
        }

        fn initialize_block(header: &<Block as BlockT>::Header) -> ExtrinsicInclusionMode {
            Executive::initialize_block(header)
        }
    }

    impl sp_api::Metadata<Block> for Runtime {
        fn metadata() -> OpaqueMetadata {
            OpaqueMetadata::new(Runtime::metadata().into())
        }

        fn metadata_at_version(version: u32) -> Option<OpaqueMetadata> {
            Runtime::metadata_at_version(version)
        }

        fn metadata_versions() -> Vec<u32> {
            Runtime::metadata_versions()
        }
    }

    impl sp_block_builder::BlockBuilder<Block> for Runtime {
        fn apply_extrinsic(extrinsic: <Block as BlockT>::Extrinsic) -> sp_runtime::ApplyExtrinsicResult {
            Executive::apply_extrinsic(extrinsic)
        }

        fn finalize_block() -> <Block as BlockT>::Header {
            Executive::finalize_block()
        }

        fn inherent_extrinsics(
            data: sp_inherents::InherentData,
        ) -> Vec<<Block as BlockT>::Extrinsic> {
            crate::composed::inherent_extrinsics(data)
        }

        fn check_inherents(
            block: <Block as BlockT>::LazyBlock,
            data: sp_inherents::InherentData,
        ) -> sp_inherents::CheckInherentsResult {
            crate::composed::check_inherents(block, data)
        }
    }

    impl sp_transaction_pool::runtime_api::TaggedTransactionQueue<Block> for Runtime {
        fn validate_transaction(
            source: sp_runtime::transaction_validity::TransactionSource,
            tx: <Block as BlockT>::Extrinsic,
            block_hash: <Block as BlockT>::Hash,
        ) -> sp_runtime::transaction_validity::TransactionValidity {
            Executive::validate_transaction(source, tx, block_hash)
        }
    }

    impl sp_offchain::OffchainWorkerApi<Block> for Runtime {
        fn offchain_worker(header: &<Block as BlockT>::Header) {
            Executive::offchain_worker(header)
        }
    }

    impl sp_session::SessionKeys<Block> for Runtime {
        fn generate_session_keys(
            owner: Vec<u8>,
            seed: Option<Vec<u8>>,
        ) -> sp_session::OpaqueGeneratedSessionKeys {
            sp_session::OpaqueGeneratedSessionKeys::from(
                crate::session::opaque::SessionKeys::generate(&owner, seed),
            )
        }

        fn decode_session_keys(encoded: Vec<u8>) -> Option<Vec<(Vec<u8>, sp_runtime::KeyTypeId)>> {
            crate::session::opaque::SessionKeys::decode_into_raw_public_keys(&encoded)
        }
    }

    impl sp_consensus_aura::AuraApi<Block, AuraId> for Runtime {
        fn slot_duration() -> sp_consensus_aura::SlotDuration {
            sp_consensus_aura::SlotDuration::from_millis(crate::MILLISECS_PER_BLOCK)
        }

        fn authorities() -> Vec<AuraId> {
            pallet_aura::Authorities::<Runtime>::get().into_inner()
        }
    }

    impl sp_consensus_grandpa::GrandpaApi<Block> for Runtime {
        fn grandpa_authorities() -> sp_consensus_grandpa::AuthorityList {
            Grandpa::grandpa_authorities()
        }

        fn current_set_id() -> sp_consensus_grandpa::SetId {
            Grandpa::current_set_id()
        }

        // Equivocation reporting is disabled (see `pallet_grandpa::Config` in `configs.rs`): there
        // is no key-ownership proof to mint and no unsigned report to submit.
        fn submit_report_equivocation_unsigned_extrinsic(
            _equivocation_proof: sp_consensus_grandpa::EquivocationProof<
                <Block as BlockT>::Hash,
                sp_runtime::traits::NumberFor<Block>,
            >,
            _key_owner_proof: sp_consensus_grandpa::OpaqueKeyOwnershipProof,
        ) -> Option<()> {
            None
        }

        fn generate_key_ownership_proof(
            _set_id: sp_consensus_grandpa::SetId,
            _authority_id: sp_consensus_grandpa::AuthorityId,
        ) -> Option<sp_consensus_grandpa::OpaqueKeyOwnershipProof> {
            None
        }
    }

    #[cfg(feature = "runtime-benchmarks")]
    impl frame_benchmarking::Benchmark<Block> for Runtime {

        fn benchmark_metadata(
            extra: bool,
        ) -> (
            Vec<frame_benchmarking::BenchmarkList>,
            Vec<frame_support::traits::StorageInfo>,
        ) {

            use frame_support::traits::StorageInfoTrait;

            let mut list = Vec::<frame_benchmarking::BenchmarkList>::new();
            frame_benchmarking::list_benchmark!(list, extra, pallet_meshline_ledger, Ledger);
            (list, crate::AllPalletsWithSystem::storage_info())
        }

        fn dispatch_benchmark(
            config: frame_benchmarking::BenchmarkConfig,
        ) -> Result<Vec<frame_benchmarking::BenchmarkBatch>, alloc::string::String> {
            use frame_support::traits::WhitelistedStorageKeys;

            let whitelist = crate::AllPalletsWithSystem::whitelisted_storage_keys();
            let mut batches = Vec::<frame_benchmarking::BenchmarkBatch>::new();
            let params = (&config, &whitelist);
            frame_benchmarking::add_benchmark!(params, batches, pallet_meshline_ledger, Ledger);
            Ok(batches)
        }
    }

    impl sp_genesis_builder::GenesisBuilder<Block> for Runtime {
        fn build_state(config: Vec<u8>) -> sp_genesis_builder::Result {
            frame_support::genesis_builder_helper::build_state::<RuntimeGenesisConfig>(config)
        }

        fn get_preset(id: &Option<sp_genesis_builder::PresetId>) -> Option<Vec<u8>> {
            // One preset, `development`: the runtime's default genesis, which is the ratified
            // parameter set and the premine with no authorities. The node's dev chain spec builds
            // its genesis in Rust and adds its accounts on top; this preset exists so tools that
            // build state through the GenesisBuilder API (`benchmark pallet`) start from the same
            // parameters rather than from an empty chain.
            if let Some(name) = id.as_deref() {
                if name != sp_genesis_builder::DEV_RUNTIME_PRESET {
                    return None;
                }
            }
            // Passing no name makes the helper serialise `RuntimeGenesisConfig::default()`.
            frame_support::genesis_builder_helper::get_preset::<RuntimeGenesisConfig>(&None, |_| {
                None
            })
        }

        fn preset_names() -> Vec<sp_genesis_builder::PresetId> {
            alloc::vec![sp_genesis_builder::PresetId::from(
                sp_genesis_builder::DEV_RUNTIME_PRESET
            )]
        }
    }
}
