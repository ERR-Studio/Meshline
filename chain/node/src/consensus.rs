// SPDX-License-Identifier: GPL-3.0-or-later
//! Aura authoring and the GRANDPA voter.
//!
//! Split from `service.rs` because it is a different responsibility: `service.rs` assembles the
//! client, database, network and RPC, and this file is the consensus half.
//!
//! **GRANDPA runs on every node, Aura only on authorities.** A full node that merely imported the
//! occasional stored justification would lag the finalized head the validators agree on — with a
//! justification written every 512 blocks, its `chain_getFinalizedHead` would be stale for hours.
//! The GRANDPA voter started without a keystore follows the network's votes without signing.

use std::{sync::Arc, time::Duration};

use sc_service::{error::Error as ServiceError, Role, TaskManager};
use sc_transaction_pool_api::OffchainTransactionPoolFactory;
use sp_consensus_aura::sr25519::AuthorityPair as AuraPair;
use sp_keystore::KeystorePtr;

use meshline_chain_runtime::Block;

use crate::service::{FullClient, FullPool, FullSelectChain};

/// How long GRANDPA waits for gossip before it considers a round stalled.
const GRANDPA_GOSSIP_DURATION: Duration = Duration::from_millis(333);
/// GRANDPA writes a justification at least this often, in blocks.
const GRANDPA_JUSTIFICATION_PERIOD: u32 = 512;

/// Everything the consensus duties need, handed over by `service.rs`.
///
/// Deliberately not a `&Configuration`: consensus must start after `spawn_tasks`, which takes the
/// configuration by value, so the handful of values it needs travel on their own.
pub struct Authoring<'a> {
    /// Whether this node is an authority: Aura runs only then, and only then does GRANDPA sign.
    pub role: Role,
    /// The node's name, which names the GRANDPA voter in logs and telemetry.
    pub node_name: String,
    /// The GRANDPA network protocol, derived from the genesis hash and the chain id.
    pub protocol_name: sc_network::ProtocolName,
    /// Author blocks even while the node considers itself offline.
    pub force_authoring: bool,
    /// The metrics registry, when metrics are on.
    pub prometheus: Option<sc_service::config::PrometheusConfig>,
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
    /// The node's keystore. Aura and GRANDPA keys are inserted here from `--alice` and friends;
    /// a node that holds none of them follows finality without signing.
    pub keystore: KeystorePtr,
    /// GRANDPA's link to the block import worker.
    pub grandpa_link: sc_consensus_grandpa::LinkHalf<Block, FullClient, FullSelectChain>,
    /// GRANDPA's notification stream, built with its network protocol.
    pub notification_service: Box<dyn sc_network::NotificationService>,
    /// Network sync status and justification sink.
    pub sync_service: Arc<sc_network_sync::SyncingService<Block>>,
    /// The network, for GRANDPA's peer set.
    pub network: Arc<dyn sc_network::service::traits::NetworkService>,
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

/// Start finality on every node, and block production when this one is an authority.
///
/// # Errors
///
/// Fails when the runtime's slot duration cannot be read or the GRANDPA voter cannot be built.
pub fn spawn_consensus(authoring: Authoring<'_>) -> Result<(), ServiceError> {
    let is_authority = authoring.role.is_authority();
    if is_authority {
        let aura = start_aura(&authoring)?;
        authoring
            .task_manager
            .spawn_essential_handle()
            .spawn("aura", None, aura);
    }

    let registry = authoring
        .prometheus
        .as_ref()
        .map(|config| config.registry.clone());
    let voter = sc_consensus_grandpa::run_grandpa_voter(sc_consensus_grandpa::GrandpaParams {
        config: sc_consensus_grandpa::Config {
            gossip_duration: GRANDPA_GOSSIP_DURATION,
            justification_generation_period: GRANDPA_JUSTIFICATION_PERIOD,
            observer_enabled: false,
            local_role: authoring.role,
            name: Some(authoring.node_name.clone()),
            // Only an authority signs votes; a full node follows the set with no keys.
            keystore: is_authority.then(|| authoring.keystore.clone()),
            telemetry: None,
            protocol_name: authoring.protocol_name.clone(),
        },
        link: authoring.grandpa_link,
        network: authoring.network.clone(),
        sync: authoring.sync_service.clone(),
        notification_service: authoring.notification_service,
        voting_rule: sc_consensus_grandpa::VotingRulesBuilder::default().build(),
        prometheus_registry: registry,
        shared_voter_state: sc_consensus_grandpa::SharedVoterState::empty(),
        telemetry: None,
        offchain_tx_pool_factory: OffchainTransactionPoolFactory::new(
            authoring.transaction_pool.clone(),
        ),
    })?;
    authoring
        .task_manager
        .spawn_essential_handle()
        .spawn("grandpa-voter", None, voter);
    Ok(())
}

/// The Aura authoring worker. Authority-only: it holds the slot key and signs blocks.
fn start_aura(
    authoring: &Authoring<'_>,
) -> Result<impl std::future::Future<Output = ()>, ServiceError> {
    let proposer_factory = sc_basic_authorship::ProposerFactory::new(
        authoring.task_manager.spawn_handle(),
        authoring.client.clone(),
        authoring.transaction_pool.clone(),
        authoring.prometheus.as_ref().map(|config| &config.registry),
        None,
    );
    let slot_duration = sc_consensus_aura::slot_duration(&*authoring.client)?;
    sc_consensus_aura::start_aura::<AuraPair, _, _, _, _, _, _, _, _, _, _>(
        sc_consensus_aura::StartAuraParams {
            slot_duration,
            client: authoring.client.clone(),
            select_chain: authoring.select_chain.clone(),
            block_import: authoring.block_import.clone(),
            proposer_factory,
            sync_oracle: authoring.sync_service.clone(),
            // GRANDPA's justifications reach peers over its own protocol, so Aura does not need to
            // hand them to the sync service.
            justification_sync_link: (),
            create_inherent_data_providers: move |_, ()| async move { Ok(inherents(slot_duration)) },
            force_authoring: authoring.force_authoring,
            backoff_authoring_blocks: Some(
                sc_consensus_slots::BackoffAuthoringOnFinalizedHeadLagging::default(),
            ),
            keystore: authoring.keystore.clone(),
            block_proposal_slot_portion: sc_consensus_slots::SlotProportion::new(2.0 / 3.0),
            max_block_proposal_slot_portion: None,
            telemetry: None,
            compatibility_mode: Default::default(),
        },
    )
    .map_err(|e| ServiceError::Application(Box::new(e)))
}
