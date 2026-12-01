//! 角色配置读取（ADR-0013、C-ROLE-3、C-ROLE-6）。
//!
//! 路径按 ADR-0013 §1 的顺序找：`--config <path>` 最优先，其次是环境变量 `MESHLINE_CONFIG`，
//! 再是平台默认位置（用户级优先于系统级）。**角色只能来自配置文件**：外壳没有、也不接受
//! `--role` 这类开关（C-ROLE-1）。
//!
//! 解析是「按需读取」而不是「完整校验」：ADR-0013 §3 把整份 schema 的校验交给
//! `meshline-node check-config`，外壳只读它要显示的两项（`[node].roles`、`[network].public_addresses`）。
//! 如果外壳也做严格校验，同一份文件就会有两套判定，节点接受的配置可能被界面拒绝——那正是
//! C-ROLE-2 不允许的分叉。外壳自己只拒绝三种情况：TOML 读不出来、`schema_version` 不认识、
//! 以及启用了需要公网地址的角色却没有地址（与 `Role::needs_public_address` 一致，ADR-0013 §3）。

use std::path::Path;

use meshline_node::{Role, RoleConfig};
use serde::Deserialize;

use crate::client::api::ClientApiError;
use crate::client::types::{RoleOrigin, RoleSnapshot};

use self::paths::{explicit_path, platform_paths};

pub mod paths;

/// 这份代码认识的 schema 版本。不认识的版本直接拒绝，不猜测字段含义。
const SCHEMA_VERSION: u32 = 1;

/// ADR-0013 的配置形状里，外壳关心的那几项。未列出的键留给节点。
#[derive(Debug, Deserialize)]
struct ConfigFile {
    schema_version: Option<u32>,
    profile_name: Option<String>,
    node: Option<NodeSection>,
    network: Option<NetworkSection>,
}

#[derive(Debug, Deserialize)]
struct NodeSection {
    roles: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
struct NetworkSection {
    public_addresses: Option<Vec<String>>,
}

/// 读取角色。文件都不存在时按普通用户设备的默认角色启动；其余失败一律上报。
///
/// # Errors
///
/// 配置文件存在但读不出来、TOML 语法错误、`schema_version` 不认识、角色名未知，或启用了需要
/// 公网地址的角色却没有 `[network].public_addresses` 时，返回
/// [`ClientApiErrorKind::ConfigInvalid`]。
///
/// [`ClientApiErrorKind::ConfigInvalid`]: crate::client::api::ClientApiErrorKind::ConfigInvalid
pub fn load() -> Result<RoleSnapshot, ClientApiError> {
    if let Some(explicit) = explicit_path() {
        return read_explicit(&explicit);
    }
    let candidates = platform_paths()?;
    for candidate in &candidates {
        match std::fs::read_to_string(candidate) {
            Ok(text) => return parse(&text, &candidate.display().to_string()),
            // 文件不存在就继续找下一个位置；其余任何错误（权限、I/O）都必须上报，
            // 否则一份读不出来的配置会被当成「没配置」，界面显示的角色就是错的。
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(ClientApiError::config_invalid(format!(
                    "读不了角色配置 {}：{error}",
                    candidate.display()
                )));
            }
        }
    }
    let path = candidates.first().cloned().unwrap_or_default();
    Ok(default_snapshot(&path))
}

/// 只读显式指定的那一份：它必须存在，读不出来就是错。
fn read_explicit(path: &Path) -> Result<RoleSnapshot, ClientApiError> {
    match std::fs::read_to_string(path) {
        Ok(text) => parse(&text, &path.display().to_string()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Err(
            ClientApiError::config_invalid(format!("指定的角色配置 {} 不存在", path.display())),
        ),
        Err(error) => Err(ClientApiError::config_invalid(format!(
            "读不了角色配置 {}：{error}",
            path.display()
        ))),
    }
}

/// 把配置文本解析成角色快照。与文件系统无关，便于测试。
fn parse(text: &str, source: &str) -> Result<RoleSnapshot, ClientApiError> {
    let file: ConfigFile = toml::from_str(text)
        .map_err(|error| ClientApiError::config_invalid(format!("{source}：{error}")))?;

    if let Some(version) = file.schema_version
        && version != SCHEMA_VERSION
    {
        return Err(ClientApiError::config_invalid(format!(
            "{source}：schema_version = {version}，只认识 {SCHEMA_VERSION}"
        )));
    }

    let mut config = RoleConfig::client();
    for key in file.node.and_then(|node| node.roles).unwrap_or_default() {
        let role = role_from_key(&key).ok_or_else(|| {
            ClientApiError::config_invalid(format!(
                "{source}：未知角色 {key}，只接受 client / relay / storage / bootstrap"
            ))
        })?;
        config = config.with_role(role);
    }

    let addresses = file
        .network
        .and_then(|network| network.public_addresses)
        .unwrap_or_default();
    for role in config.roles() {
        if role.needs_public_address() && addresses.is_empty() {
            return Err(ClientApiError::config_invalid(format!(
                "{source}：角色 {} 要求公网地址，但 [network].public_addresses 是空的",
                role_key(*role)
            )));
        }
    }

    Ok(RoleSnapshot {
        roles: config
            .roles()
            .iter()
            .map(|role| role_key(*role).to_owned())
            .collect(),
        public_address: addresses.into_iter().next(),
        profile_name: file.profile_name,
        source: source.to_owned(),
        origin: RoleOrigin::File,
    })
}

/// 文件不存在时的快照：普通用户设备的默认角色（C-ROLE-3）。
fn default_snapshot(path: &Path) -> RoleSnapshot {
    let config = RoleConfig::client();
    RoleSnapshot {
        roles: config
            .roles()
            .iter()
            .map(|role| role_key(*role).to_owned())
            .collect(),
        public_address: None,
        profile_name: None,
        source: path.display().to_string(),
        origin: RoleOrigin::Default,
    }
}

/// 角色的配置写法。名字与 `meshline_node::Role` 一一对应，不另立一套。
const fn role_key(role: Role) -> &'static str {
    match role {
        Role::Client => "client",
        Role::Relay => "relay",
        Role::Storage => "storage",
        Role::Bootstrap => "bootstrap",
    }
}

fn role_from_key(key: &str) -> Option<Role> {
    Role::ALL.into_iter().find(|role| role_key(*role) == key)
}

#[cfg(test)]
mod tests;
