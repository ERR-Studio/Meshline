// SPDX-License-Identifier: GPL-3.0-or-later
//! 角色配置文件（ADR-0013）。
//!
//! 一个 TOML 文件是角色的**唯一**来源：没有 `--role` 开关，同一份二进制读哪种配置就承担哪种
//! 职责（`C-ROLE-1`、`C-ROLE-3`）。解析分两步：认得的键全部读进来，认不得的键立刻报错；然后
//! 由 [`validate`] 做跨段一致性检查。

use std::fs;
use std::path::Path;

pub mod link;
pub mod network;
pub mod platform;
pub mod schema;
pub mod services;
pub mod storage;
pub mod transport;
pub mod units;
mod validate;

pub use link::{BluetoothSection, LoraSection, WifiDirectSection};
pub use network::{NatSection, NetworkSection};
pub use platform::{AdminSection, ChainSection, LimitsSection, MetadataSection};
pub use schema::{Keystore, LogLevel, NodeConfig, NodeSection, RoleName, SCHEMA_VERSION};
pub use services::{BootstrapSection, RelaySection};
pub use storage::{ErasureSection, StorageSection};
pub use transport::{ChannelName, InternetSection, QuicSection, TcpSection, TransportSection};

/// 配置读取失败的原因。
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// 文件读不出来。
    #[error("cannot read config file {path}: {source}")]
    Io {
        /// 尝试读取的路径。
        path: String,
        /// 底层错误。
        #[source]
        source: std::io::Error,
    },
    /// 文件不是合法 TOML，或含未定义的键；`message` 里带行列号。
    #[error("config file {path} was rejected: {message}")]
    Parse {
        /// 文件路径。
        path: String,
        /// 解析器的说明，含出错位置。
        message: String,
    },
    /// 语法没问题，但违反了 ADR-0013 §3 的一条规则。
    #[error("config is invalid: {rule} — {detail}")]
    Invalid {
        /// 被违反的规则。
        rule: &'static str,
        /// 具体到哪个键、错在哪。
        detail: String,
    },
}

impl ConfigError {
    /// 构造一条规则错误。
    pub(crate) fn invalid(rule: &'static str, detail: String) -> Self {
        Self::Invalid { rule, detail }
    }
}

impl NodeConfig {
    /// 从文件读取并校验。
    ///
    /// # Errors
    ///
    /// 文件不可读、不是合法 TOML、含未知键或违反 ADR-0013 §3 时返回错误。
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let text = fs::read_to_string(path).map_err(|source| ConfigError::Io {
            path: path.display().to_string(),
            source,
        })?;
        Self::parse_at(&text, path.display().to_string())
    }

    /// 从文本读取并校验，错误里以 `<inline>` 作为路径。
    ///
    /// # Errors
    ///
    /// 同 [`NodeConfig::load`]。
    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        Self::parse_at(text, "<inline>".to_owned())
    }

    fn parse_at(text: &str, path: String) -> Result<Self, ConfigError> {
        let config: Self = toml::from_str(text).map_err(|error| ConfigError::Parse {
            path: path.clone(),
            message: error.to_string(),
        })?;
        config.validate()?;
        Ok(config)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Role;

    fn client_config() -> String {
        r#"
schema_version = 1
profile_name = "home-laptop"
[node]
roles = ["client"]
data_dir = "/var/lib/meshline"
"#
        .to_owned()
    }

    #[test]
    fn a_valid_client_file_loads_with_the_adr_defaults() {
        let config = NodeConfig::parse(&client_config()).expect("valid config");
        assert_eq!(config.schema_version, SCHEMA_VERSION);
        assert_eq!(config.profile_name.as_deref(), Some("home-laptop"));
        assert_eq!(config.roles(), vec![Role::Client]);
        assert_eq!(
            config
                .node
                .key_path()
                .expect("key path")
                .display()
                .to_string(),
            "/var/lib/meshline/identity.key"
        );
        assert_eq!(
            config
                .node
                .contacts_path()
                .expect("contacts")
                .display()
                .to_string(),
            "/var/lib/meshline/contacts.toml"
        );
        assert!(!config.relay.enabled && !config.storage.enabled);
        assert!(config.network.announce_external);
        assert_eq!(config.network.nat.direct_timeout_ms, 8_000);
    }

    #[test]
    fn an_unknown_key_is_rejected_and_named() {
        let text = client_config().replace("profile_name", "profile_nam");
        let error = NodeConfig::parse(&text).expect_err("unknown key");
        let message = error.to_string();
        assert!(message.contains("profile_nam"), "{message}");
        assert!(message.contains("unknown field"), "{message}");
    }

    #[test]
    fn a_missing_required_key_is_rejected_and_named() {
        let text = r#"
schema_version = 1
[node]
data_dir = "/var/lib/meshline"
"#;
        let error = NodeConfig::parse(text).expect_err("missing roles");
        assert!(error.to_string().contains("roles"), "{error}");
    }

    #[test]
    fn a_role_less_file_is_rejected() {
        let text = r#"
schema_version = 1
[node]
roles = []
data_dir = "/var/lib/meshline"
"#;
        let error = NodeConfig::parse(text).expect_err("empty roles");
        assert!(
            error.to_string().contains("roles must not be empty"),
            "{error}"
        );
    }

    #[test]
    fn an_unknown_schema_version_is_rejected() {
        let text = client_config().replace("schema_version = 1", "schema_version = 7");
        let error = NodeConfig::parse(&text).expect_err("version");
        assert!(error.to_string().contains("schema_version"), "{error}");
    }
}
