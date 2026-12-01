// SPDX-License-Identifier: GPL-3.0-or-later
//! Command line surface: the shared node flags plus the subcommands this node supports.

use clap::Parser;
use sc_cli::RunCmd;

/// The Meshline incentive chain node.
#[derive(Debug, Parser)]
#[command(
    name = "meshline-chain-node",
    version = env!("SUBSTRATE_CLI_IMPL_VERSION"),
    about,
    author,
    long_about = None
)]
pub struct Cli {
    /// The subcommand to run; without one the node runs.
    #[command(subcommand)]
    pub subcommand: Option<Subcommand>,

    /// Flags shared by every node: base path, chain, networking, RPC endpoints.
    #[command(flatten)]
    pub run: RunCmd,
}

/// What the node can be asked to do besides run.
#[derive(Debug, clap::Subcommand)]
pub enum Subcommand {
    /// Print a chain spec as JSON, so a network's genesis is a file rather than a build.
    ExportChainSpec(sc_cli::ExportChainSpecCmd),
}
