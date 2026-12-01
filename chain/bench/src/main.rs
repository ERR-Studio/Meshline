// SPDX-License-Identifier: GPL-3.0-or-later
//! Measures the chain runtime's extrinsic weights.
//!
//! Thin wrapper over `frame-benchmarking-cli`'s `benchmark pallet`: it exists so the measurement
//! runs in its own feature graph (see `chain/bench/Cargo.toml`), and so the command in
//! `chain/README.md` is one line. The runtime code comes from `--runtime`, so the measurement runs
//! the runtime's wasm blob exactly as `scripts/benchmark.sh` built it.

use clap::Parser;
use frame_benchmarking_cli::PalletCmd;

/// Arguments: whichever `benchmark pallet` flags the measurement needs.
#[derive(Debug, Parser)]
#[command(name = "meshline-chain-bench", about, version)]
struct Cli {
    /// The measurement to run.
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, clap::Subcommand)]
enum Command {
    /// Measure pallet extrinsics and print their weights.
    Pallet(PalletCmd),
}

fn main() -> sc_cli::Result<()> {
    match Cli::parse().command {
        Command::Pallet(cmd) => cmd
            .run_with_spec::<sp_runtime::traits::BlakeTwo256, sp_io::SubstrateHostFunctions>(None),
    }
}
