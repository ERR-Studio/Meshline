// SPDX-License-Identifier: GPL-3.0-or-later
//! The node's command line: which subcommand runs, and the `SubstrateCli` wiring behind it.

use clap::Parser;
use sc_cli::{Result, SubstrateCli};

use crate::cli::{Cli, Subcommand};

/// Parse the arguments and run what they ask for.
pub fn run() -> Result<()> {
    let cli = Cli::parse();

    match &cli.subcommand {
        Some(Subcommand::ExportChainSpec(cmd)) => {
            let id = if cmd.chain.is_empty() {
                cli.run.shared_params.chain.clone().unwrap_or_default()
            } else {
                cmd.chain.clone()
            };
            cmd.run(cli.load_spec(&id)?)
        }
        None => {
            let runner = cli.create_runner(&cli.run)?;
            runner.run_node_until_exit(|config| async move {
                crate::service::new_full(config).map_err(sc_cli::Error::Service)
            })
        }
    }
}

impl SubstrateCli for Cli {
    fn impl_name() -> String {
        "Meshline chain node".into()
    }

    fn impl_version() -> String {
        env!("SUBSTRATE_CLI_IMPL_VERSION").into()
    }

    fn description() -> String {
        env!("CARGO_PKG_DESCRIPTION").into()
    }

    fn author() -> String {
        env!("CARGO_PKG_AUTHORS").into()
    }

    fn support_url() -> String {
        "https://github.com/err-studio/meshline".into()
    }

    fn copyright_start_year() -> i32 {
        2026
    }

    fn load_spec(&self, id: &str) -> std::result::Result<Box<dyn sc_service::ChainSpec>, String> {
        match id {
            "" | "dev" => Ok(Box::new(crate::chain_spec::development_config()?)),
            path => Ok(Box::new(crate::chain_spec::ChainSpec::from_json_file(
                path.into(),
            )?)),
        }
    }
}
