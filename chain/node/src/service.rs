// SPDX-License-Identifier: GPL-3.0-or-later
//! The node's service: client, import queue, network, RPC, Aura authoring and GRANDPA.
//!
//! This is a solochain assembly of the pinned `sc-service` train. Aura produces blocks, GRANDPA
//! finalizes them, and the RPC server comes from `sc_service::spawn_tasks`, which registers
//! `system`, `chain`, `state` and `author` — everything the smoke script and a developer need.

use std::sync::Arc;

use sc_client_api::BlockBackend;
use sc_consensus::{DefaultImportQueue, LongestChain};
use sc_network::config::FullNetworkConfiguration;
use sc_service::{
    config::Configuration, error::Error as ServiceError, BuildNetworkParams, PartialComponents,
    SpawnTasksParams, TaskManager,
};
use sp_consensus_aura::sr25519::AuthorityPair as AuraPair;

use meshline_chain_runtime::{apis::RuntimeApi, Block};

/// Networking backend this node uses: the stock libp2p worker.
pub type Net = sc_network::NetworkWorker<Block, sp_core::H256>;
/// The client every component shares.
pub type FullClient = sc_service::TFullClient<
    Block,
    RuntimeApi,
    sc_executor::WasmExecutor<sp_io::SubstrateHostFunctions>,
>;
/// The database backend.
pub type FullBackend = sc_service::TFullBackend<Block>;
/// Chain selection: the longest chain, as Aura and GRANDPA expect on a solochain.
pub type FullSelectChain = LongestChain<FullBackend, Block>;
/// The transaction pool handle.
pub type FullPool = sc_transaction_pool::TransactionPoolHandle<Block>;

/// GRANDPA's justification generation period, shared with the import queue.
const GRANDPA_JUSTIFICATION_PERIOD: u32 = 512;

/// Everything `new_full` needs from `new_partial`.
pub type NewFull = PartialComponents<
    FullClient,
    FullBackend,
    FullSelectChain,
    DefaultImportQueue<Block>,
    FullPool,
    (
        sc_consensus_grandpa::LinkHalf<Block, FullClient, FullSelectChain>,
        sc_consensus_grandpa::GrandpaBlockImport<FullBackend, Block, FullClient, FullSelectChain>,
    ),
>;

/// Build the client, import queue and pool, before anything is spawned.
///
/// Both Aura and GRANDPA are wired here: the Aura import queue verifies slot authorship and defers
/// justification checks to the GRANDPA block import it wraps.
pub fn new_partial(config: &Configuration) -> Result<NewFull, ServiceError> {
    let executor = sc_service::new_wasm_executor::<sp_io::SubstrateHostFunctions>(&config.executor);
    let (client, backend, keystore_container, task_manager) =
        sc_service::new_full_parts::<Block, RuntimeApi, _>(config, None, executor, vec![])?;
    let client = Arc::new(client);
    let select_chain = LongestChain::new(backend.clone());

    let (grandpa_block_import, grandpa_link) = sc_consensus_grandpa::block_import(
        client.clone(),
        GRANDPA_JUSTIFICATION_PERIOD,
        &(client.clone() as Arc<_>),
        select_chain.clone(),
        None,
    )?;
    let slot_duration = sc_consensus_aura::slot_duration(&*client)?;
    let import_queue = sc_consensus_aura::import_queue::<AuraPair, _, _, _, _, _>(
        sc_consensus_aura::ImportQueueParams {
            block_import: grandpa_block_import.clone(),
            justification_import: Some(Box::new(grandpa_block_import.clone())),
            client: client.clone(),
            create_inherent_data_providers: move |_, ()| async move {
                Ok(crate::consensus::inherents(slot_duration))
            },
            spawner: &task_manager.spawn_essential_handle(),
            registry: config.prometheus_registry(),
            check_for_equivocation: Default::default(),
            telemetry: None,
            compatibility_mode: Default::default(),
        },
    )?;

    let transaction_pool = sc_transaction_pool::Builder::new(
        task_manager.spawn_essential_handle(),
        client.clone(),
        config.role.is_authority().into(),
    )
    .with_options(config.transaction_pool.clone())
    .with_prometheus(config.prometheus_registry())
    .build();

    Ok(PartialComponents {
        client,
        backend,
        task_manager,
        keystore_container,
        select_chain,
        import_queue,
        transaction_pool,
        other: (grandpa_link, grandpa_block_import),
    })
}

/// Run a node to completion. The returned manager keeps it alive until the process is stopped.
pub fn new_full(config: Configuration) -> Result<TaskManager, ServiceError> {
    let PartialComponents {
        client,
        backend,
        mut task_manager,
        import_queue,
        keystore_container,
        select_chain,
        transaction_pool,
        other: (grandpa_link, block_import),
    } = new_partial(&config)?;

    let metrics = sc_network::service::NotificationMetrics::new(config.prometheus_registry());
    let mut net_config = FullNetworkConfiguration::<Block, sp_core::H256, Net>::new(
        &config.network,
        config
            .prometheus_config
            .as_ref()
            .map(|cfg| cfg.registry.clone()),
    );
    let genesis_hash = client
        .block_hash(0)?
        .ok_or_else(|| ServiceError::Other("the genesis block is missing".into()))?;
    let (grandpa_protocol, notification_service) =
        sc_consensus_grandpa::grandpa_peers_set_config::<Block, Net>(
            sc_consensus_grandpa::protocol_standard_name(&genesis_hash, &config.chain_spec),
            metrics.clone(),
            net_config.peer_store_handle(),
        );
    net_config.add_notification_protocol(grandpa_protocol);

    let (network, system_rpc_tx, tx_handler_controller, sync_service, _bitswap) =
        sc_service::build_network(BuildNetworkParams {
            config: &config,
            net_config,
            client: client.clone(),
            transaction_pool: transaction_pool.clone(),
            spawn_handle: task_manager.spawn_handle(),
            spawn_essential_handle: task_manager.spawn_essential_handle(),
            import_queue,
            block_announce_validator_builder: None,
            warp_sync_config: None,
            block_relay: None,
            metrics,
            gap_sync_body_policy: None,
        })?;

    // GRANDPA's protocol name comes from the genesis hash and the chain id, and both are only
    // borrowable while `config` is still here: `spawn_tasks` takes it by value.
    let protocol_name =
        sc_consensus_grandpa::protocol_standard_name(&genesis_hash, &config.chain_spec);
    let node_name = config.network.node_name.clone();
    let role = config.role;
    let force_authoring = config.force_authoring;
    let prometheus = config.prometheus_config.clone();

    let _rpc_handlers = sc_service::spawn_tasks(SpawnTasksParams {
        config,
        client: client.clone(),
        backend,
        task_manager: &mut task_manager,
        keystore: keystore_container.keystore(),
        transaction_pool: transaction_pool.clone(),
        // `spawn_tasks` already registers `system`, `chain`, `state` and `author`. A Meshline
        // specific RPC (querying `Ledger::Escrows`, say) would be merged here.
        rpc_builder: Box::new(|_| Ok(jsonrpsee::RpcModule::new(()))),
        network: network.clone(),
        system_rpc_tx,
        tx_handler_controller,
        sync_service: sync_service.clone(),
        telemetry: None,
        tracing_execute_block: None,
    })?;

    // Consensus starts *after* `spawn_tasks`, and that order is load-bearing: `spawn_tasks` is what
    // seeds the keystore from `--alice` and friends, through
    // `sp_session::generate_initial_session_keys`. A GRANDPA voter that starts before its key is
    // there finds no local authority in the round it opens, silently declines to vote in it
    // (`voting.is_active()` is false, so the round jumps straight to `Prevoted`), and never
    // finalizes anything. Aura survives the same race because its worker looks the key up per slot.
    //
    // Finality runs on every node; `spawn_consensus` starts Aura only for an authority.
    crate::consensus::spawn_consensus(crate::consensus::Authoring {
        role,
        node_name,
        protocol_name,
        force_authoring,
        prometheus,
        client,
        transaction_pool,
        select_chain,
        block_import,
        keystore: keystore_container.keystore(),
        grandpa_link,
        notification_service,
        sync_service,
        network,
        task_manager: &mut task_manager,
    })?;

    Ok(task_manager)
}
