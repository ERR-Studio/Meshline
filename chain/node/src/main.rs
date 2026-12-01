// SPDX-License-Identifier: GPL-3.0-or-later
//! The Meshline incentive chain node.
//!
//! Aura authors blocks, GRANDPA finalizes them, and `sc-service` serves the JSON-RPC endpoint.
//! `chain/README.md` documents how to run it and how to drive the smoke transaction.

#![warn(missing_docs)]
// `clap`'s subcommand enums and `sc_cli::Error` are large by construction, and this binary builds
// and runs once rather than passing them around.
#![allow(clippy::large_enum_variant, clippy::result_large_err)]

mod chain_spec;
mod cli;
mod command;
mod consensus;
mod service;

fn main() -> sc_cli::Result<()> {
    command::run()
}
