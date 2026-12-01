// SPDX-License-Identifier: GPL-3.0-or-later
//! 配置文件的根结构与 `[node]` 段（ADR-0013 §2）。
//!
//! 角色**只**来自这里：没有 `--role` 开关，同一份二进制读哪种配置就承担哪种职责（`C-ROLE-1`）。
//! 未知键一律报错——写错的配置宁可起不来，也不能悄悄降级成一个功能残缺的节点。

use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::config::network::NetworkSection;
use crate::config::platform::{AdminSection, ChainSection, LimitsSection, MetadataSection};
use crate::config::services::{BootstrapSection, RelaySection};
use crate::config::storage::StorageSection;
use crate::config::transport::TransportSection;

/// 本实现认识的配置版本。
pub const SCHEMA_VERSION: u32 = 1;

/// 一份完整的节点配置。
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeConfig {
    /// 配置格式版本；不认识的版本直接拒绝启动（ADR-0013 §3）。
    pub schema_version: u32,
    /// 人类可读的标签，只用于日志与界面。
    #[serde(default)]
    pub profile_name: Option<String>,
    /// 身份与角色。
    pub node: NodeSection,
    /// 网络与地址声明。
    #[serde(default)]
    pub network: NetworkSection,
    /// 节点发现。
    #[serde(default)]
    pub bootstrap: BootstrapSection,
    /// 中继。
    #[serde(default)]
    pub relay: RelaySection,
    /// 存储。
    #[serde(default)]
    pub storage: StorageSection,
    /// 传输通道。
    #[serde(default)]
    pub transport: TransportSection,
    /// 激励链。
    #[serde(default)]
    pub chain: ChainSection,
    /// 元数据保护。
    #[serde(default)]
    pub metadata: MetadataSection,
    /// 资源上限。
    #[serde(default)]
    pub limits: LimitsSection,
    /// 管理接口。
    #[serde(default)]
    pub admin: AdminSection,
}

/// `[node]`：角色、数据目录、密钥路径与日志级别。
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeSection {
    /// 角色开关集合，与 [`crate::Role`] 一一对应，不得为空。
    pub roles: Vec<RoleName>,
    /// 数据目录；默认的密钥与联系人路径都相对它。
    #[serde(default)]
    pub data_dir: Option<PathBuf>,
    /// 主密钥与设备子密钥的存放路径。**是路径，不是密钥**（`B5`）。
    #[serde(default)]
    pub identity_key_path: Option<PathBuf>,
    /// 密钥存放方式。
    #[serde(default)]
    pub keystore: Keystore,
    /// 日志级别。
    #[serde(default)]
    pub log_level: LogLevel,
}

impl NodeSection {
    /// 密钥文件的最终路径：显式配置优先，否则落在 `data_dir/identity.key`。
    ///
    /// # Errors
    ///
    /// 两者都没写时返回 `None`，由校验层报出缺的是哪一个键。
    #[must_use]
    pub fn key_path(&self) -> Option<PathBuf> {
        match (&self.identity_key_path, &self.data_dir) {
            (Some(path), _) => Some(path.clone()),
            (None, Some(dir)) => Some(dir.join("identity.key")),
            (None, None) => None,
        }
    }

    /// 分片仓库目录：与密钥文件放在同一目录下的 `shards/`。
    ///
    /// 与联系人簿同一个理由：一处备份就带走身份、联系人和活得过重启的分片。密钥路径没有父目录
    /// 时退回工作目录下的 `shards/`，而不是悄悄退回一张内存表。
    #[must_use]
    pub fn shards_dir(&self) -> Option<PathBuf> {
        let key = self.key_path()?;
        Some(
            key.parent()
                .filter(|dir| !dir.as_os_str().is_empty())
                .map_or_else(|| PathBuf::from("shards"), |dir| dir.join("shards")),
        )
    }

    /// 本端状态目录：密钥文件所在目录。历史、群、频道与联系人簿都落在它下面。
    ///
    /// 密钥文件没有父目录时退回工作目录，与 [`NodeSection::history_dir`] 的选择一致。
    #[must_use]
    pub fn vault_dir(&self) -> Option<PathBuf> {
        let key = self.key_path()?;
        Some(
            key.parent()
                .filter(|dir| !dir.as_os_str().is_empty())
                .map_or_else(|| PathBuf::from("."), Path::to_path_buf),
        )
    }

    /// 历史日志目录：与密钥文件放在同一目录下的 `history/`，理由同联系人簿。
    #[must_use]
    pub fn history_dir(&self) -> Option<PathBuf> {
        let key = self.key_path()?;
        Some(
            key.parent()
                .filter(|dir| !dir.as_os_str().is_empty())
                .map_or_else(|| PathBuf::from("history"), |dir| dir.join("history")),
        )
    }

    /// 联系人簿路径：与密钥文件放在同一目录，这样一处备份就带走身份与联系人。
    #[must_use]
    pub fn contacts_path(&self) -> Option<PathBuf> {
        let key = self.key_path()?;
        key.parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .map(|dir| dir.join("contacts.toml"))
            .or_else(|| Some(Path::new("contacts.toml").to_path_buf()))
    }
}

/// 配置文件里的角色名。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RoleName {
    /// 普通用户设备的默认职责。
    Client,
    /// 为他人中继报文。
    Relay,
    /// 为他人存放分片。
    Storage,
    /// 提供 bootstrap 引导。
    Bootstrap,
}

impl From<RoleName> for crate::Role {
    fn from(name: RoleName) -> Self {
        match name {
            RoleName::Client => Self::Client,
            RoleName::Relay => Self::Relay,
            RoleName::Storage => Self::Storage,
            RoleName::Bootstrap => Self::Bootstrap,
        }
    }
}

/// 密钥存放方式。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Keystore {
    /// 只认操作系统密钥库（Linux Secret Service / macOS Keychain / Windows Credential Manager）。
    /// 这台机器没有可用的密钥库时启动失败，不退回口令。
    Os,
    /// 有密钥库就用密钥库，没有就退回口令（Argon2id）。
    ///
    /// 名字沿用 ADR-0013 的 `file`：它说的是「设备密钥不在这份配置里、由本地设备保管」，
    /// 而不是「密钥以明文文件落盘」——见 [`crate::vault`]。
    #[default]
    File,
}

/// 日志级别。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    /// 只记错误。
    Error,
    /// 记错误与警告。
    Warn,
    /// 默认级别。
    #[default]
    Info,
    /// 连装配细节一起记。
    Debug,
}
