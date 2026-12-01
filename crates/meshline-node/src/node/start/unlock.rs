// SPDX-License-Identifier: GPL-3.0-or-later
//! 启动时的两件「打开盘上的东西」：解锁设备密钥，以及把旧版本的明文状态封盘。
//!
//! 两件都排在身份之前，因为身份密钥本身就是密文。它们失败的方式必须能被区分：锁着（要口令）不是
//! 坏了，明文没迁完也不是「历史是空的」。

use crate::config::{Keystore, NodeConfig};
use crate::error::NodeError;
use crate::node::Node;
use crate::vault::Vault;
use crate::vault::source::Source;

impl Node {
    /// 按配置解锁本端状态库。
    ///
    /// 外壳先解锁、再把 [`Vault`] 交给 [`Node::start_with_vault`]：口令由界面问来，节点自己不弹终端
    /// 提示。身份文件缺失、密钥库不可用、状态库锁着都在这一步分出胜负。
    ///
    /// # Errors
    ///
    /// 配置里没有状态目录、身份文件不存在、没有可用的密钥库且问不到口令时返回错误。
    pub fn unlock_vault(config: &NodeConfig) -> Result<Vault, NodeError> {
        open(config)
    }

    /// 按配置解锁或首次建库，**不要求身份文件已存在**。
    ///
    /// `meshline init-keystore` 走这条：它存在的意义就是把那份身份文件造出来，所以「缺身份」不是它
    /// 的失败条件，而是它的任务。
    ///
    /// # Errors
    ///
    /// 配置里没有状态目录、没有可用的密钥库且问不到口令时返回错误。
    pub fn unlock_vault_for_init(config: &NodeConfig) -> Result<Vault, NodeError> {
        super::unlock::open_policy(config)
    }
}

/// 按配置决定设备密钥从哪来：`keystore = "os"` 只认 OS 密钥库，`file` 允许回退到口令。
///
/// 外壳也走这条：它先解锁，再把 [`Vault`] 交给 `Node::start_with_vault`。这样「身份文件缺失」这条
/// 判断只有一处，界面不会在缺身份时先问一遍口令。
pub(crate) fn open(config: &NodeConfig) -> Result<Vault, NodeError> {
    open_with(config, Source::Prompt)
}

/// 同 [`open`]，但用的是调用方给的口令（`--passphrase-fd`、systemd 凭据、界面）。
pub(crate) fn open_with(config: &NodeConfig, source: Source<'_>) -> Result<Vault, NodeError> {
    // 身份文件不存在时先报这条：缺身份是更根本的原因，先问一次口令再告诉人「缺身份」只会绕远路。
    if let Some(key_path) = config.node.key_path()
        && std::fs::metadata(&key_path).is_err()
    {
        return Err(crate::keystore::KeystoreError::Missing {
            path: key_path.display().to_string(),
        }
        .into());
    }
    open_policy_with(config, source)
}

/// 只按配置的密钥来源策略解锁，不检查身份文件（`init-keystore` 走这条：它就是为了造那份文件）。
pub(crate) fn open_policy(config: &NodeConfig) -> Result<Vault, NodeError> {
    open_policy_with(config, Source::Prompt)
}

/// 同 [`open_policy`]，但口令来自调用方。`keystore = "os"` 时口令无处可用，那份配置只认密钥库。
pub(crate) fn open_policy_with(
    config: &NodeConfig,
    source: Source<'_>,
) -> Result<Vault, NodeError> {
    let dir = config
        .node
        .vault_dir()
        .ok_or_else(|| NodeError::unsupported("the state directory", "node.data_dir"))?;
    let vault = match config.node.keystore {
        Keystore::Os => Vault::unlock_keychain_only(&dir)?,
        Keystore::File => Vault::unlock_with_source(&dir, source)?,
    };
    Ok(vault)
}
