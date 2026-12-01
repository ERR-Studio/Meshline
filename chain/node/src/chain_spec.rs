// SPDX-License-Identifier: GPL-3.0-or-later
//! The node's chain specs.
//!
//! One spec exists: `dev`, a single-authority development chain. Its genesis is the runtime's
//! default genesis — the ratified economic parameters, the premine into the treasury and the reward
//! pool — plus the addresses that make it runnable: one Aura and one GRANDPA authority (Alice), a
//! funded set of dev accounts, and the genesis treasury signers.
//!
//! This is test material. The seven real genesis keys and their custody are ADR-0012's open
//! organizational question; nothing here should be treated as a production genesis.

use sc_service::ChainType;
use sp_keyring::{Ed25519Keyring, Sr25519Keyring};

use meshline_chain_runtime::{RuntimeGenesisConfig, WASM_BINARY};

/// The chain spec type this node reads and writes.
pub type ChainSpec = sc_service::GenericChainSpec<sc_service::NoExtension>;

/// Balance each dev account starts with: 1,000 Coin, enough for any charge the price list produces.
const DEV_BALANCE: u128 = 1_000 * meshline_chain_primitives::NANO_PER_COIN;
/// Dev accounts genesis funds. They are also the treasury signers below, so a dev chain can
/// approve a treasury proposal without any extra setup.
const DEV_ACCOUNTS: [Sr25519Keyring; 5] = [
    Sr25519Keyring::Alice,
    Sr25519Keyring::Bob,
    Sr25519Keyring::Charlie,
    Sr25519Keyring::Dave,
    Sr25519Keyring::Eve,
];
/// Multisig approval count for the dev treasury: the ADR-0002 genesis threshold.
const DEV_TREASURY_THRESHOLD: u32 = 3;

fn wasm() -> Result<&'static [u8], String> {
    WASM_BINARY.ok_or_else(|| {
        "the runtime's wasm blob is missing: build without SKIP_WASM_BUILD".to_string()
    })
}

/// The genesis JSON this node's specs are built from.
fn genesis_patch() -> Result<serde_json::Value, String> {
    let mut genesis = RuntimeGenesisConfig::default();
    genesis.aura.authorities = vec![Sr25519Keyring::Alice.public().into()];
    genesis.grandpa.authorities = vec![(Ed25519Keyring::Alice.public().into(), 1)];
    genesis.balances.balances = DEV_ACCOUNTS
        .iter()
        .map(|account| (account.to_account_id(), DEV_BALANCE))
        .collect();
    genesis.treasury.signers = DEV_ACCOUNTS
        .iter()
        .map(|account| account.to_account_id())
        .collect();
    genesis.treasury.threshold = DEV_TREASURY_THRESHOLD;
    serde_json::to_value(&genesis).map_err(|e| format!("genesis config does not serialise: {e}"))
}

/// The single-authority development chain.
///
/// # Errors
///
/// Fails when the runtime wasm blob is absent (a `SKIP_WASM_BUILD` build) or the genesis config
/// cannot be serialised.
pub fn development_config() -> Result<ChainSpec, String> {
    let mut properties = serde_json::Map::new();
    properties.insert("tokenSymbol".into(), serde_json::json!("MESH"));
    properties.insert("tokenDecimals".into(), serde_json::json!(9));
    Ok(ChainSpec::builder(wasm()?, None)
        .with_name("Meshline Dev")
        .with_id("meshline_dev")
        .with_chain_type(ChainType::Development)
        .with_properties(properties)
        .with_genesis_config_patch(genesis_patch()?)
        .build())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patch() -> serde_json::Value {
        match genesis_patch() {
            Ok(patch) => patch,
            Err(e) => panic!("the dev genesis patch must build: {e}"),
        }
    }

    #[test]
    fn dev_genesis_runs_one_authority_and_funds_the_dev_accounts() {
        let genesis = patch();
        assert_eq!(
            genesis["aura"]["authorities"].as_array().map(Vec::len),
            Some(1)
        );
        assert_eq!(
            genesis["grandpa"]["authorities"].as_array().map(Vec::len),
            Some(1)
        );
        assert_eq!(
            genesis["balances"]["balances"].as_array().map(Vec::len),
            Some(DEV_ACCOUNTS.len())
        );
    }

    #[test]
    fn dev_genesis_starts_a_three_of_five_treasury() {
        let genesis = patch();
        assert_eq!(genesis["treasury"]["threshold"].as_u64(), Some(3));
        assert_eq!(
            genesis["treasury"]["signers"].as_array().map(Vec::len),
            Some(DEV_ACCOUNTS.len())
        );
    }

    #[test]
    fn the_economic_parameters_are_the_ratified_ones() {
        // The dev spec must not invent a second price list; it inherits the runtime's defaults.
        let genesis = patch();
        let economy = &genesis["ledger"]["economy"];
        assert_eq!(
            economy["msg_base_fee"].as_u64(),
            Some(meshline_chain_primitives::EconomyConfig::ratified().msg_base_fee as u64)
        );
    }

    #[test]
    fn a_missing_runtime_blob_is_an_error_not_a_panic() {
        // `SKIP_WASM_BUILD` builds have no blob; the spec builder must say so rather than unwrap.
        if WASM_BINARY.is_none() {
            assert!(development_config().is_err());
        }
    }
}
