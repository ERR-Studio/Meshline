//! 角色配置读取（规格「统一二进制与角色配置」、C-ROLE-3、C-ROLE-6）。
//!
//! 路径只来自环境变量 `MESHLINE_CONFIG` 或平台默认位置；没有命令行开关，也没有第二个入口。
//! 文件不存在时按普通用户设备的默认角色启动，文件存在但读不动时**报错而不是猜**——退回客户端
//! 角色会让一台本该转发或存储的服务器悄悄降级。
//!
//! 文件格式是临时的：规格 §9 第 12 项「角色配置文件的格式与配置项」还没有 ADR，这里只认一个最小
//! 子集（`roles`、`public_ip`），并且严格解析（未知字段即失败），这样 ADR 定稿后不会出现「文件里
//! 写了配置却被静默忽略」。角色的语义本身来自 `meshline-node`，本模块只负责把文本变成角色集合。

use std::net::IpAddr;
use std::path::{Path, PathBuf};

use meshline_node::{Role, RoleConfig};
use serde::Deserialize;

use crate::client::api::ClientApiError;
use crate::client::types::{RoleOrigin, RoleSnapshot};

/// 指向角色配置文件的环境变量。
pub const CONFIG_ENV: &str = "MESHLINE_CONFIG";

/// 配置文件里允许出现的键。
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RoleFile {
    roles: Option<Vec<String>>,
    public_ip: Option<String>,
}

/// 读取角色。文件不存在走默认角色，其余失败一律上报。
///
/// # Errors
///
/// 配置文件存在但读不出来、TOML 语法错误、出现未知字段、角色名未知，或启用了需要公网地址的角色
/// 却没有配 `public_ip` 时，返回 [`ClientApiErrorKind::ConfigInvalid`]。
///
/// [`ClientApiErrorKind::ConfigInvalid`]: crate::client::api::ClientApiErrorKind::ConfigInvalid
pub fn load() -> Result<RoleSnapshot, ClientApiError> {
    let path = config_path()?;
    match std::fs::read_to_string(&path) {
        Ok(text) => parse(&text, &path.display().to_string()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(default_snapshot(&path)),
        Err(error) => Err(ClientApiError::config_invalid(format!(
            "读不了角色配置 {}：{error}",
            path.display()
        ))),
    }
}

/// 把配置文本解析成角色快照。与文件系统无关，便于测试。
fn parse(text: &str, source: &str) -> Result<RoleSnapshot, ClientApiError> {
    let file: RoleFile = toml::from_str(text)
        .map_err(|error| ClientApiError::config_invalid(format!("{source}：{error}")))?;

    let mut config = RoleConfig::client();
    for key in file.roles.unwrap_or_default() {
        let role = role_from_key(&key).ok_or_else(|| {
            ClientApiError::config_invalid(format!(
                "{source}：未知角色 {key}，只接受 client / relay / storage / bootstrap"
            ))
        })?;
        config = config.with_role(role);
    }

    let public_ip = match file.public_ip.as_deref() {
        Some(raw) => Some(raw.parse::<IpAddr>().map_err(|error| {
            ClientApiError::config_invalid(format!(
                "{source}：public_ip {raw} 不是合法地址（{error}）"
            ))
        })?),
        None => None,
    };

    for role in config.roles() {
        if role.needs_public_address() && public_ip.is_none() {
            return Err(ClientApiError::config_invalid(format!(
                "{source}：角色 {} 要求公网地址，但 public_ip 没有配置",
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
        public_ip: public_ip.map(|ip| ip.to_string()),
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
        public_ip: None,
        source: path.display().to_string(),
        origin: RoleOrigin::Default,
    }
}

fn config_path() -> Result<PathBuf, ClientApiError> {
    if let Some(explicit) = std::env::var_os(CONFIG_ENV) {
        return Ok(PathBuf::from(explicit));
    }
    platform_default().ok_or_else(|| {
        ClientApiError::config_invalid(format!(
            "既没有设置 {CONFIG_ENV}，也找不到平台默认的配置目录"
        ))
    })
}

fn platform_default() -> Option<PathBuf> {
    let file = "config.toml";
    if cfg!(windows) {
        let base = PathBuf::from(std::env::var_os("APPDATA")?);
        return Some(base.join("meshline").join(file));
    }
    if cfg!(target_os = "macos") {
        let home = PathBuf::from(std::env::var_os("HOME")?);
        return Some(home.join("Library/Application Support/meshline").join(file));
    }
    let base = match std::env::var_os("XDG_CONFIG_HOME") {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(std::env::var_os("HOME")?).join(".config"),
    };
    Some(base.join("meshline").join(file))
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
