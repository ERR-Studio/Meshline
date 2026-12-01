// SPDX-License-Identifier: GPL-3.0-or-later
//! 配置文件路径：命令行、环境变量与平台默认位置（ADR-0013 §1）。
//!
//! 解析本体不在这里：外壳用 `meshline_node::NodeConfig` 读同一份文件（`client::node::config`），
//! 所以同一份配置不会有两套判定。这个模块只回答「该读哪个文件」。

pub mod paths;

pub use paths::{CONFIG_ENV, explicit_path, platform_paths};
