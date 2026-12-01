// SPDX-License-Identifier: GPL-3.0-or-later
//! 配置文件路径：命令行、环境变量与平台默认位置（ADR-0013 §1）。

use std::path::PathBuf;

use crate::client::errors::ClientApiError;

/// 指向角色配置文件的环境变量。命令行 `--config` 优先于它。
pub const CONFIG_ENV: &str = "MESHLINE_CONFIG";

/// 命令行 `--config <path>` 或 `--config=<path>`，其次是环境变量。
pub fn explicit_path() -> Option<PathBuf> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if let Some(value) = arg.strip_prefix("--config=") {
            return Some(PathBuf::from(value));
        }
        if arg == "--config" {
            return args.next().map(PathBuf::from);
        }
    }
    std::env::var_os(CONFIG_ENV).map(PathBuf::from)
}

/// 平台默认位置，用户级在前（ADR-0013 §1：用户级覆盖系统级）。
///
/// # Errors
///
/// 两个平台目录变量都不存在时返回 [`ClientApiErrorKind::ConfigInvalid`]。
///
/// [`ClientApiErrorKind::ConfigInvalid`]: crate::client::api::ClientApiErrorKind::ConfigInvalid
pub fn platform_paths() -> Result<Vec<PathBuf>, ClientApiError> {
    let file = "config.toml";
    let mut paths = Vec::new();
    let env = |name: &str| std::env::var_os(name).map(PathBuf::from);
    if cfg!(windows) {
        if let Some(user) = env("APPDATA") {
            paths.push(user.join("Meshline").join(file));
        }
        if let Some(system) = env("PROGRAMDATA") {
            paths.push(system.join("Meshline").join(file));
        }
    } else if cfg!(target_os = "macos") {
        if let Some(home) = env("HOME") {
            paths.push(home.join("Library/Application Support/Meshline").join(file));
        }
        paths.push(PathBuf::from("/Library/Application Support/Meshline").join(file));
    } else {
        let base = env("XDG_CONFIG_HOME").or_else(|| env("HOME").map(|home| home.join(".config")));
        if let Some(base) = base {
            paths.push(base.join("meshline").join(file));
        }
        paths.push(PathBuf::from("/etc/meshline").join(file));
    }
    if paths.is_empty() {
        return Err(ClientApiError::config_invalid(format!(
            "既没有 --config / {CONFIG_ENV}，也找不到平台默认的配置目录"
        )));
    }
    Ok(paths)
}
