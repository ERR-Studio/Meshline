//! Aura authoring and the GRANDPA voter.
//!
//! Split from `service.rs` because it is a different responsibility: `service.rs` assembles the
//! client, database, network and RPC, and this file is the consensus half — what a node does with
//! them when it is an authority.

use std::{sync::Arc, time::Duration};

use sc_service::{config::Configuration, error::Error as ServiceError, TaskManager};
use sc_transaction_pool_api::OffchainTransactionPoolFactory;
use sp_consensus_aura::sr25519::AuthorityPair as AuraPair;
use sp_keystore::KeystorePtr;

use meshline_chain_runtime::Block;

use crate::service::{FullClient, FullPool, FullSelectChain};

/// How long GRANDPA waits for gossip before it considers a round stalled.
const GRANDPA_GOSSIP_DURATION: Duration = Duration::from_millis(333);
/// GRANDPA writes a justification at least this often, in blocks.
const GRANDPA_JUSTIFICATION_PERIOD: u32 = 512;

/// Everything authority duties need, handed over by `service.rs`.
pub struct Authoring<'a> {
    /// Node configuration: role, keystore, telemetry settings.
    pub config: &'a Configuration,
    /// The client blocks are authored on.
    pub client: Arc<FullClient>,
    /// Where blocks are proposed from.
    pub transaction_pool: Arc<FullPool>,
    /// Chain selection, shared with the import queue.
    pub select_chain: FullSelectChain,
    /// The GRANDPA block import the Aura worker imports through.
    pub block_import: sc_consensus_grandpa::GrandpaBlockImport<
        sc_service::TFullBackend<Block>,
        Block,
        FullClient,
        FullSelectChain,
    >,
    /// The node's keystore: Aura and GRANDPA keys are inserted here from `--alice` and friends.
    pub keystore: KeystorePtr,
    /// GRANDPA's link to the block import worker.
    pub grandpa_link: sc_consensus_grandpa::LinkHalf<Block, FullClient, FullSelectChain>,
    /// GRANDPA's notification stream, built with its network protocol.
    pub notification_service: Box<dyn sc_network::NotificationService>,
    /// Network sync status and justification sink.
    pub sync_service: Arc<sc_network_sync::SyncingService<Block>>,
    /// The network, for GRANDPA's peer set.
    pub network: Arc<dyn sc_network::service::traits::NetworkService>,
    /// The chain's genesis hash, which names the GRANDPA protocol.
    pub genesis_hash: sp_core::H256,
    /// Where the Aura worker and the GRANDPA voter are spawned.
    pub task_manager: &'a mut TaskManager,
}

/// The inherents a block must carry: the wall clock, and the Aura slot derived from it.
pub(crate) fn inherents(
    slot_duration: sc_consensus_aura::SlotDuration,
) -> (
    sp_consensus_aura::inherents::InherentDataProvider,
    sp_timestamp::InherentDataProvider,
) {
    let timestamp = sp_timestamp::InherentDataProvider::from_system_time();
    let slot = sp_consensus_aura::inherents::InherentDataProvider::from_timestamp_and_slot_duration(
        *timestamp,
        slot_duration,
    );
    (slot, timestamp)
}

/// Start block production and finality.
///
/// # Errors
///
/// Fails when the runtime's slot duration cannot be read or the GRANDPA voter cannot be built.
pub fn spawn_authoring(authoring: Authoring<'_>) -> Result<(), ServiceError> {
    let Authoring {
        config,
        client,
        transaction_pool,
        select_chain,
        block_import,
        keystore,
        grandpa_link,
        notification_service,
        sync_service,
        network,
        genesis_hash,
        task_manager,
    } = authoring;

    let proposer_factory = sc_basic_authorship::ProposerFactory::new(
        task_manager.spawn_handle(),
        client.clone(),
        transaction_pool.clone(),
        config.prometheus_registry(),
        None,
    );
    let slot_duration = sc_consensus_aura::slot_duration(&*client)?;
    let aura = sc_consensus_aura::start_aura::<AuraPair, _, _, _, _, _, _, _, _, _, _>(
        sc_consensus_aura::StartAuraParams {
            slot_duration,
            client: client.clone(),
            select_chain,
            block_import,
            proposer_factory,
            sync_oracle: sync_service.clone(),
            // GRANDPA's justifications reach peers over its own protocol, so Aura does not need to
            // hand them to the sync service.
            justification_sync_link: (),
            create_inherent_data_providers: move |_, ()| async move { Ok(inherents(slot_duration)) },
            force_authoring: config.force_authoring,
            backoff_authoring_blocks: Some(
                sc_consensus_slots::BackoffAuthoringOnFinalizedHeadLagging::default(),
            ),
            keystore: keystore.clone(),
            block_proposal_slot_portion: sc_consensus_slots::SlotProportion::new(2.0 / 3.0),
            max_block_proposal_slot_portion: None,
            telemetry: None,
            compatibility_mode: Default::default(),
        },
    )?;
    task_manager
        .spawn_essential_handle()
        .spawn("aura", None, aura);

    let grandpa_voter =
        sc_consensus_grandpa::run_grandpa_voter(sc_consensus_grandpa::GrandpaParams {
            config: sc_consensus_grandpa::Config {
                gossip_duration: GRANDPA_GOSSIP_DURATION,
                justification_generation_period: GRANDPA_JUSTIFICATION_PERIOD,
                observer_enabled: false,
                local_role: config.role,
                name: Some(config.network.node_name.clone()),
                keystore: Some(keystore),
                telemetry: None,
                protocol_name: sc_consensus_grandpa::protocol_standard_name(
                    &genesis_hash,
                    &config.chain_spec,
                ),
            },
            link: grandpa_link,
            network,
            sync: sync_service,
            notification_service,
            voting_rule: sc_consensus_grandpa::VotingRulesBuilder::default().build(),
            prometheus_registry: config.prometheus_registry().cloned(),
            shared_voter_state: sc_consensus_grandpa::SharedVoterState::empty(),
            telemetry: None,
            offchain_tx_pool_factory: OffchainTransactionPoolFactory::new(transaction_pool),
        })?;
    task_manager
        .spawn_essential_handle()
        .spawn("grandpa-voter", None, grandpa_voter);
    Ok(())
}
