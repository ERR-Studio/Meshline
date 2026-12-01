// SPDX-License-Identifier: GPL-3.0-or-later
//! Build script: exposes the git commit as `SUBSTRATE_CLI_IMPL_VERSION` for `--version`.

fn main() {
    substrate_build_script_utils::generate_cargo_keys();
    substrate_build_script_utils::rerun_if_git_head_changed();
}
