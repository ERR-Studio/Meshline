// SPDX-License-Identifier: GPL-3.0-or-later
//! 跨段的校验（ADR-0013 §3）。
//!
//! 校验的目标只有一条：**任何写错的配置都不会悄悄降级成一个功能残缺的节点**。因此每一条
//! 规则都在启动时跑一遍，失败即拒绝启动，并且错误里点名是哪一个键、违反了哪条规则。

use std::time::Duration;

use meshline_storage::{ErasurePolicy, StorageError};

use crate::Role;
use crate::config::ConfigError;
use crate::config::schema::{NodeConfig, RoleName, SCHEMA_VERSION};
use crate::config::units;

/// ADR-0005 的 `standard` 档：10 数据块 + 4 校验块。
const STANDARD: (u16, u16) = (10, 4);

/// ADR-0005 的 `hardened` 档：10 数据块 + 6 校验块。
const HARDENED: (u16, u16) = (10, 6);

impl NodeConfig {
    /// 关掉未知键之后再做跨段校验。
    ///
    /// # Errors
    ///
    /// 版本不认识、角色为空、角色与开关不一致、缺少地址或密钥路径、档位自相矛盾时返回错误。
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.schema_version != SCHEMA_VERSION {
            return Err(ConfigError::invalid(
                "schema_version is not supported",
                format!(
                    "this binary reads schema_version {SCHEMA_VERSION}, the file says {}",
                    self.schema_version
                ),
            ));
        }
        if self.node.roles.is_empty() {
            return Err(ConfigError::invalid(
                "roles must not be empty",
                "`node.roles` is the only source of role; name at least one of \
                 client, relay, storage, bootstrap"
                    .to_owned(),
            ));
        }
        let roles = self.roles();
        if roles.iter().any(|role| role.needs_public_address())
            && self.network.public_addresses.is_empty()
        {
            return Err(ConfigError::invalid(
                "a server-style role needs a public address",
                "`node.roles` asks for relay, storage or bootstrap but `network.public_addresses` \
                 is empty; an unreachable node that calls itself a relay only pollutes the DHT"
                    .to_owned(),
            ));
        }
        if self.relay.enabled && !roles.contains(&Role::Relay) {
            return Err(ConfigError::invalid(
                "relay.enabled contradicts node.roles",
                "`relay.enabled = true` but `node.roles` has no \"relay\"; role comes from config, \
                 and the switch must agree with it"
                    .to_owned(),
            ));
        }
        if self.storage.enabled && !roles.contains(&Role::Storage) {
            return Err(ConfigError::invalid(
                "storage.enabled contradicts node.roles",
                "`storage.enabled = true` but `node.roles` has no \"storage\"".to_owned(),
            ));
        }
        if self.bootstrap.serve != roles.contains(&Role::Bootstrap) {
            return Err(ConfigError::invalid(
                "bootstrap.serve contradicts node.roles",
                "`bootstrap.serve` must be true exactly when `node.roles` contains \"bootstrap\""
                    .to_owned(),
            ));
        }
        if self.bootstrap.mode.trim() == "custom" && self.bootstrap.custom.is_empty() {
            return Err(ConfigError::invalid(
                "bootstrap.mode = custom needs entries",
                "`bootstrap.custom` is empty; use mode = \"off\" to disable bootstrap peers or \
                 mode = \"auto\" to accept the built-in list"
                    .to_owned(),
            ));
        }
        if self.node.key_path().is_none() {
            return Err(ConfigError::invalid(
                "the keystore path is missing",
                "set `node.identity_key_path`, or `node.data_dir` so the key can default to \
                 `<data_dir>/identity.key`"
                    .to_owned(),
            ));
        }
        self.erasure_policy_for_profile()?;
        self.nat_timing()?;
        self.check_transport()?;
        Ok(())
    }

    /// 配置声明的角色集合。
    #[must_use]
    pub fn roles(&self) -> Vec<Role> {
        let mut roles: Vec<Role> = self.node.roles.iter().copied().map(Role::from).collect();
        roles.sort_unstable();
        roles.dedup();
        roles
    }

    /// 装配层使用的角色开关。客户端职责始终在里面（`C-ROLE-3`）。
    #[must_use]
    pub fn role_config(&self) -> crate::RoleConfig {
        self.roles()
            .into_iter()
            .fold(crate::RoleConfig::client(), crate::RoleConfig::with_role)
    }

    /// 打洞与回退的时序参数（ADR-0004），取自 `[network.nat]`。
    ///
    /// # Errors
    ///
    /// `probe_interval` 不可解析时返回错误。
    pub fn nat_timing(&self) -> Result<(Duration, u8, Duration), ConfigError> {
        let nat = &self.network.nat;
        let probe = units::duration(&nat.probe_interval)?;
        Ok((
            Duration::from_millis(nat.direct_timeout_ms),
            nat.max_punch_attempts,
            probe,
        ))
    }

    /// 配置里的冗余档位。`auto` 返回 `None`，表示按密文长度取档（ADR-0005）。
    ///
    /// # Errors
    ///
    /// 档位名不认识、或写死的块数与档位表不符时返回错误。
    pub fn erasure_policy_for_profile(&self) -> Result<Option<ErasurePolicy>, ConfigError> {
        let erasure = &self.storage.erasure;
        let expected = match erasure.profile.as_str() {
            "auto" => return Ok(None),
            "standard" => STANDARD,
            "hardened" => HARDENED,
            other => {
                return Err(ConfigError::invalid(
                    "storage.erasure.profile is unknown",
                    format!("`{other}` is not one of auto, standard, hardened"),
                ));
            }
        };
        if (erasure.data_blocks, erasure.parity_blocks) != expected {
            return Err(ConfigError::invalid(
                "storage.erasure blocks contradict the profile",
                format!(
                    "profile `{}` is {}+{}, the file says {}+{}; set profile = \"auto\" to let \
                     the size tiers choose",
                    erasure.profile,
                    expected.0,
                    expected.1,
                    erasure.data_blocks,
                    erasure.parity_blocks
                ),
            ));
        }
        let policy = ErasurePolicy::new(erasure.data_blocks, erasure.parity_blocks)
            .map_err(|error| storage_error("storage.erasure", error))?;
        Ok(Some(policy))
    }

    /// 分片与地址的格式自检。
    fn check_transport(&self) -> Result<(), ConfigError> {
        units::bytes(&self.storage.erasure.shard_size_min)?;
        units::bytes(&self.storage.erasure.shard_size_max)?;
        units::duration(&self.transport.internet.quic.keepalive)?;
        units::duration(&self.chain.param_cache)?;
        let enabled = &self.transport.enabled;
        if !enabled.contains(&crate::config::transport::ChannelName::Internet) {
            return Err(ConfigError::invalid(
                "the internet channel is disabled",
                "this binary binds no local link yet, so `transport.enabled` must contain \
                 \"internet\""
                    .to_owned(),
            ));
        }
        Ok(())
    }

    /// 角色名列表，便于日志与错误信息。
    #[must_use]
    pub fn role_names(&self) -> Vec<RoleName> {
        self.node.roles.clone()
    }
}

fn storage_error(key: &'static str, error: StorageError) -> ConfigError {
    ConfigError::invalid(key, error.to_string())
}
