// SPDX-License-Identifier: GPL-3.0-or-later
//! 角色配置：外壳只**解析一次**，而且用的是节点自己的类型。
//!
//! 以前外壳有一套自己的「按需读取」解析器，只认四个键，于是同一份文件会有两套判定。现在读的是
//! `meshline_node::NodeConfig`：节点接受的配置外壳一定接受，节点拒绝的外壳照原文拒绝。界面需要的
//! 那几项（角色、标签、公网地址）从它上面取。
//!
//! 文件一个都找不到时按普通用户设备的默认角色（`client`，C-ROLE-3）。这种情况外壳**不**写文件、
//! 也**不**替用户猜一个身份：节点会因为缺密钥文件而明确失败，界面显示那条原因。

use std::path::{Path, PathBuf};

use meshline_node::config::NodeConfig;
use meshline_node::{Role, RoleConfig};

use crate::client::errors::ClientApiError;
use crate::client::startup::{RoleOrigin, RoleSnapshot};

use crate::role_config::paths::{explicit_path, platform_data_dir, platform_paths};

/// 一份解析好的配置，以及它来自哪里。
#[derive(Debug)]
pub(crate) struct NodeProfile {
    /// 配置文件路径；`None` 表示一个都没找到。
    pub(crate) path: Option<PathBuf>,
    /// 节点的配置类型；文件不存在时为 `None`。
    pub(crate) config: Option<NodeConfig>,
    /// 界面显示用的角色快照。
    pub(crate) snapshot: RoleSnapshot,
}

impl NodeProfile {
    /// 联系人簿路径。节点自己也是从这里读，外壳不另定一个位置。
    pub(crate) fn contacts_path(&self) -> Option<PathBuf> {
        self.config
            .as_ref()
            .and_then(|config| config.node.contacts_path())
    }

    /// 节点自己的配置类型。外壳不另抄一份，解锁与启动都拿它去问节点。
    ///
    /// # Errors
    ///
    /// 一个配置文件都没找到时返回错误：那时没有配好的节点可起。
    pub(crate) fn configuration(&self) -> Result<&NodeConfig, ClientApiError> {
        self.config.as_ref().ok_or_else(|| {
            ClientApiError::node_unavailable(
                "startup",
                "找不到角色配置文件：节点只能按配置文件启动（C-ROLE-1、C-ROLE-3）".to_owned(),
            )
        })
    }

    /// 本端状态目录：设备密钥解锁的那份 `data_dir`，也是状态文件封盘的地方。
    ///
    /// # Errors
    ///
    /// 配置里既没有 `data_dir` 也没有密钥文件路径时返回错误：那时节点本来也起不来。
    pub(crate) fn vault_dir(&self) -> Result<PathBuf, ClientApiError> {
        self.config
            .as_ref()
            .and_then(|config| config.node.vault_dir())
            .ok_or_else(|| {
                ClientApiError::node_unavailable(
                    "startup",
                    "配置里没有状态目录：节点按 `node.data_dir`（或密钥文件所在目录）存状态"
                        .to_owned(),
                )
            })
    }

    /// 起节点用的配置路径。
    pub(crate) fn config_path(&self) -> Result<&Path, ClientApiError> {
        self.path.as_deref().ok_or_else(|| {
            ClientApiError::node_unavailable(
                "startup",
                "找不到角色配置文件：节点只能按配置文件启动（C-ROLE-1、C-ROLE-3）。\
                 把 config.toml 放到平台默认位置，或用 MESHLINE_CONFIG 指过去"
                    .to_owned(),
            )
        })
    }
}

/// 按 ADR-0013 §1 的顺序找配置文件并解析。
pub(crate) fn resolve() -> Result<NodeProfile, ClientApiError> {
    if let Some(explicit) = explicit_path() {
        return read(&explicit);
    }
    for candidate in platform_paths()? {
        match std::fs::metadata(&candidate) {
            Ok(_) => return read(&candidate),
            // 不存在就看下一个位置；其余错误（权限、I/O）必须上报，否则读不出来的配置会被当成没配置。
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(ClientApiError::config_invalid(format!(
                    "读不了角色配置 {}：{error}",
                    candidate.display()
                )));
            }
        }
    }
    let path = platform_paths()?.into_iter().next();
    // 一处都没有：写下 C-ROLE-3 的默认客户端配置。没有这一步，装好的客户端第一次启动只能显示
    // 「找不到角色配置文件」，而配置的键名与路径不是用户在头五分钟里愿意手写的东西。
    // 文件已经存在时 `ensure` 什么都不做，所以这条路径只负责「从零到能用」。
    if let Some(path) = &path {
        let data_dir = platform_data_dir().unwrap_or_else(|| path.with_file_name("data"));
        crate::client::provision::ensure(path, &data_dir)?;
        return read(path);
    }
    Ok(default_profile(None))
}

/// 读一份指定的配置。它必须存在，读不出来就是错。
pub(crate) fn read(path: &Path) -> Result<NodeProfile, ClientApiError> {
    let config = NodeConfig::load(path).map_err(|error| {
        ClientApiError::config_invalid(format!("角色配置 {} 被拒绝：{error}", path.display()))
    })?;
    let snapshot = snapshot_of(&config, path, RoleOrigin::File);
    Ok(NodeProfile {
        path: Some(path.to_path_buf()),
        config: Some(config),
        snapshot,
    })
}

/// 文件不存在时的快照：普通用户设备的默认角色（C-ROLE-3）。
fn default_profile(path: Option<PathBuf>) -> NodeProfile {
    let roles = RoleConfig::client()
        .roles()
        .iter()
        .map(|role| role_key(*role).to_owned())
        .collect();
    NodeProfile {
        snapshot: RoleSnapshot {
            roles,
            public_address: None,
            profile_name: None,
            source: path
                .as_deref()
                .map(|path| path.display().to_string())
                .unwrap_or_default(),
            origin: RoleOrigin::Default,
        },
        path: None,
        config: None,
    }
}

fn snapshot_of(config: &NodeConfig, path: &Path, origin: RoleOrigin) -> RoleSnapshot {
    RoleSnapshot {
        roles: config
            .role_names()
            .iter()
            .map(|role| role_key((*role).into()).to_owned())
            .collect(),
        public_address: config.network.public_addresses.first().cloned(),
        profile_name: config.profile_name.clone(),
        source: path.display().to_string(),
        origin,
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

#[cfg(test)]
mod tests;
