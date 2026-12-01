// SPDX-License-Identifier: GPL-3.0-or-later
//! Helpers for the smoke test: JSON-RPC, signing one `send_message`, and reading a block's events.

#![allow(dead_code)]

use codec::{Decode, Encode};
use jsonrpsee::{core::client::ClientT, rpc_params};
use serde_json::Value;
use sp_core::H256;
use sp_keyring::Sr25519Keyring;
use sp_runtime::{
    traits::{IdentifyAccount, TransactionExtension},
    MultiSignature, MultiSigner,
};

use meshline_chain_runtime::{
    Address, BlockNumber, LedgerCall, RuntimeCall, RuntimeEvent, SignedExtra, UncheckedExtrinsic,
};
use pallet_meshline_ledger::Event as LedgerEvent;

/// The envelope this smoke run pays for.
const ENVELOPE: [u8; 32] = [0x11; 32];
/// The recipient commitment the escrow records; the smoke run never spends it.
const RECIPIENT: [u8; 32] = [0x22; 32];
/// Ciphertext size, one 4 KiB envelope.
const CIPHERTEXT_LEN: u32 = 4_096;
/// How long the run waits for blocks before it calls the node hung.
const BLOCK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(180);

pub type Client = jsonrpsee::ws_client::WsClient;

/// The implicit part of the signed payload: what each signed extension contributes that is not in
/// the call. Filling it in through the runtime would need the node's externalities; over RPC the
/// two versions and the genesis hash come from the chain itself, and nothing else contributes.
type Implicit = <SignedExtra as TransactionExtension<RuntimeCall>>::Implicit;

pub async fn rpc(
    client: &Client,
    method: &str,
    params: jsonrpsee::core::params::ArrayParams,
) -> Result<Value, String> {
    client
        .request::<Value, _>(method, params)
        .await
        .map_err(|e| format!("{method} failed: {e}"))
}

fn header_number(header: &Value) -> Result<BlockNumber, String> {
    let number = header
        .get("number")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("no block number in {header}"))?;
    BlockNumber::from_str_radix(number.trim_start_matches("0x"), 16)
        .map_err(|e| format!("bad block number {number}: {e}"))
}

pub async fn best_number(client: &Client) -> Result<BlockNumber, String> {
    header_number(&rpc(client, "chain_getHeader", rpc_params![]).await?)
}

/// The number of the block the node has *finalized*, which is GRANDPA's answer and not the best
/// block's: a node that only produced blocks would report a head that never moves.
pub async fn finalized_number(client: &Client) -> Result<BlockNumber, String> {
    let hash = rpc(client, "chain_getFinalizedHead", rpc_params![]).await?;
    let hash = hash
        .as_str()
        .ok_or_else(|| format!("no finalized hash in {hash}"))?;
    header_number(&rpc(client, "chain_getHeader", rpc_params![hash]).await?)
}

/// Wait until GRANDPA has finalized at least block `at_least`.
pub async fn wait_for_finality(
    client: &Client,
    at_least: BlockNumber,
) -> Result<BlockNumber, String> {
    let deadline = tokio::time::Instant::now() + BLOCK_TIMEOUT;
    loop {
        let number = finalized_number(client).await?;
        if number >= at_least {
            return Ok(number);
        }
        if tokio::time::Instant::now() > deadline {
            return Err(format!(
                "no block finalized within {BLOCK_TIMEOUT:?}, stuck at #{number}"
            ));
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
}

/// Wait until the node has produced at least `at_least` blocks.
pub async fn wait_for_blocks(
    client: &Client,
    at_least: BlockNumber,
) -> Result<BlockNumber, String> {
    let deadline = tokio::time::Instant::now() + BLOCK_TIMEOUT;
    loop {
        let number = best_number(client).await?;
        if number >= at_least {
            return Ok(number);
        }
        if tokio::time::Instant::now() > deadline {
            return Err(format!(
                "no block produced within {BLOCK_TIMEOUT:?}, stuck at #{number}"
            ));
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
}

/// Sign one `send_message` from Alice, with the nonce a freshly started dev chain gives her.
pub fn signed_charge(spec_version: u32, transaction_version: u32, genesis_hash: H256) -> Vec<u8> {
    let call = RuntimeCall::Ledger(LedgerCall::send_message {
        envelope: ENVELOPE,
        recipient: RECIPIENT,
        ciphertext_len: CIPHERTEXT_LEN,
        hops_max: 3,
        custody_days_max: 7,
    });
    let extra: SignedExtra = (
        frame_system::CheckNonZeroSender::<meshline_chain_runtime::Runtime>::new(),
        frame_system::CheckSpecVersion::<meshline_chain_runtime::Runtime>::new(),
        frame_system::CheckTxVersion::<meshline_chain_runtime::Runtime>::new(),
        frame_system::CheckGenesis::<meshline_chain_runtime::Runtime>::new(),
        frame_system::CheckEra::<meshline_chain_runtime::Runtime>::from(
            sp_runtime::generic::Era::Immortal,
        ),
        frame_system::CheckNonce::<meshline_chain_runtime::Runtime>::from(0),
        frame_system::CheckWeight::<meshline_chain_runtime::Runtime>::new(),
        pallet_transaction_payment::ChargeTransactionPayment::<meshline_chain_runtime::Runtime>::from(0),
    );
    let implicit: Implicit = (
        (),
        spec_version,
        transaction_version,
        genesis_hash,
        genesis_hash,
        (),
        (),
        (),
    );
    let signature = MultiSignature::Sr25519(
        (call.clone(), extra.clone(), implicit)
            .using_encoded(|payload| Sr25519Keyring::Alice.sign(payload)),
    );
    let signer = MultiSigner::Sr25519(Sr25519Keyring::Alice.public()).into_account();
    UncheckedExtrinsic::new_signed(call, Address::from(signer), signature, extra).encode()
}

/// Read the events of one block and find the charge this run submitted.
pub async fn charged_event(
    client: &Client,
    block: H256,
) -> Result<LedgerEvent<meshline_chain_runtime::Runtime>, String> {
    let key = format!(
        "0x{}{}",
        hex(&sp_io::hashing::twox_128(b"System")),
        hex(&sp_io::hashing::twox_128(b"Events"))
    );
    let stored = rpc(client, "state_getStorage", rpc_params![key, block]).await?;
    let raw = stored
        .as_str()
        .ok_or_else(|| format!("no events at {block:?}: {stored}"))?;
    let bytes = unhex(raw)?;
    let records = Vec::<frame_system::EventRecord<RuntimeEvent, H256>>::decode(&mut &bytes[..])
        .map_err(|e| format!("events at {block:?} do not decode: {e}"))?;
    records
        .into_iter()
        .find_map(|record| match record.event {
            RuntimeEvent::Ledger(event @ LedgerEvent::MessageCharged { envelope, .. })
                if envelope == ENVELOPE =>
            {
                Some(event)
            }
            _ => None,
        })
        .ok_or_else(|| "the block carries no MessageCharged event for our envelope".to_string())
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex(text: &str) -> Result<Vec<u8>, String> {
    let text = text.trim_start_matches("0x");
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).map_err(|e| format!("bad hex: {e}")))
        .collect()
}
