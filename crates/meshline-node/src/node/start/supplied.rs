// SPDX-License-Identifier: GPL-3.0-or-later
//! 口令由调用方给时的启动入口：`--passphrase-fd`、systemd 凭据、界面。
//!
//! 节点自己不弹终端提示，所以这些入口只把口令往下传，派生与核对走的是同一条 `vault` 路径——
//! 口令错了仍是同一个 [`crate::vault::VaultError::WrongPassphrase`]，与终端那条没有区别。

use std::path::Path;
use std::sync::Arc;

use crate::config::NodeConfig;
use crate::error::NodeError;
use crate::node::Node;
use crate::node::start::unlock;
use crate::vault::Vault;
use crate::vault::source::Source;

impl Node {
    /// 按配置文件启动，口令由调用方给：没有终端、也没有密钥库的场景走这条。
    ///
    /// # Errors
    ///
    /// 同 [`Node::start`]。口令错时返回 [`crate::vault::VaultError::WrongPassphrase`]。
    pub async fn start_with_passphrase(
        config_path: &Path,
        passphrase: &str,
    ) -> Result<Arc<Self>, NodeError> {
        let config = NodeConfig::load(config_path)?;
        let vault = unlock::open_with(&config, Source::Supplied(passphrase))?;
        Self::start_inner(config, vault, None).await
    }

    /// 按配置解锁，口令由调用方给。外壳先解锁、再把 [`Vault`] 交给 [`Node::start_with_vault`]。
    ///
    /// # Errors
    ///
    /// 同 [`Node::unlock_vault`]。口令错时返回 [`crate::vault::VaultError::WrongPassphrase`]。
    pub fn unlock_vault_with_passphrase(
        config: &NodeConfig,
        passphrase: &str,
    ) -> Result<Vault, NodeError> {
        unlock::open_with(config, Source::Supplied(passphrase))
    }

    /// 同 [`Node::unlock_vault_for_init`]，口令由调用方给（初始化脚本与 systemd 的首次启动）。
    ///
    /// # Errors
    ///
    /// 同 [`Node::unlock_vault_for_init`]。口令太短或不对时返回错误。
    pub fn unlock_vault_for_init_with_passphrase(
        config: &NodeConfig,
        passphrase: &str,
    ) -> Result<Vault, NodeError> {
        unlock::open_policy_with(config, Source::Supplied(passphrase))
    }
}
