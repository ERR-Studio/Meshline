//! The scripted smoke path: submit one escrow charge to a running dev node and read it back.
//!
//! `scripts/smoke.sh` starts the node and runs this test against it, so the whole path — start,
//! produce blocks, sign and submit one `Ledger::send_message`, see the event — is one command for a
//! human and one step for CI.
//!
//! The test is skipped, not failed, when `MESHLINE_RPC_URL` is unset: `cargo test --workspace` on a
//! machine with no node must stay green.

// Printing the block and the event is the point of this test: it is the smoke run's output.
#![allow(clippy::print_stdout)]

mod common;

use codec::Decode;
use common::*;
use jsonrpsee::{rpc_params, ws_client::WsClientBuilder};
use serde_json::Value;
use sp_core::H256;

#[tokio::test(flavor = "multi_thread")]
async fn a_charge_lands_in_a_block_and_emits_its_event() -> Result<(), String> {
    let Ok(url) = std::env::var("MESHLINE_RPC_URL") else {
        eprintln!("MESHLINE_RPC_URL is unset: skipping the live smoke run");
        return Ok(());
    };
    let client = WsClientBuilder::default()
        .build(&url)
        .await
        .map_err(|e| format!("cannot reach {url}: {e}"))?;

    let before = wait_for_blocks(&client, 1).await?;
    let genesis_hash = rpc(&client, "chain_getBlockHash", rpc_params![0u32])
        .await?
        .as_str()
        .and_then(|h| unhex(h).ok())
        .and_then(|b| <H256 as Decode>::decode(&mut &b[..]).ok())
        .ok_or_else(|| "the node did not report its genesis hash".to_string())?;
    let version = rpc(&client, "state_getRuntimeVersion", rpc_params![]).await?;
    let field = |name: &str| {
        version
            .get(name)
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| format!("no {name} in runtime version {version}"))
    };
    let xt = signed_charge(
        field("specVersion")?,
        field("transactionVersion")?,
        genesis_hash,
    );

    rpc(
        &client,
        "author_submitExtrinsic",
        rpc_params![format!("0x{}", hex(&xt))],
    )
    .await?;

    // The charge is in the next block at the earliest, so wait past the one that was best.
    let landed_after = wait_for_blocks(&client, before + 1).await?;
    let mut last_error = String::from("no block hash reported");
    for _ in 0..20 {
        let hash = rpc(&client, "chain_getBlockHash", rpc_params![landed_after])
            .await?
            .as_str()
            .and_then(|h| unhex(h).ok())
            .and_then(|b| <H256 as Decode>::decode(&mut &b[..]).ok())
            .ok_or_else(|| "the node did not report the best block hash".to_string())?;
        match charged_event(&client, hash).await {
            Ok(event) => {
                println!("block #{landed_after} carries the charge");
                println!("event: Ledger::{event:?}");
                return Ok(());
            }
            Err(e) => last_error = e,
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    Err(last_error)
}
