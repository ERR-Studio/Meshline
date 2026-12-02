// SPDX-License-Identifier: GPL-3.0-or-later
//! 宿主对「本端状态库锁着」这件事的处理：解锁、记住钥匙、把解锁的失败翻译成界面的两类提示。
//!
//! 设备密钥来自 OS 密钥库时这里什么都不用做：节点自己去取。没有密钥库的机器上，界面必须问一次
//! 口令（`unlock`），之后每次启动节点都带着它。口令错了返回 `vault-locked`，界面据此重问，而不是
//! 把「锁着」显示成「数据坏了」。

use meshline_node::Node;
use meshline_node::keystore::Keystore;
use meshline_node::vault::Vault;

use super::NodeHost;
use crate::client::errors::ClientApiError;

/// 状态库的元数据文件名（ADR-0015 §2、§5）。它在，这张盘就是一份已有状态库；它不在，解锁就是建库。
const METADATA: &str = "vault.toml";

impl NodeHost {
    /// 这次解锁会不会**建**一份新的状态库：`keystore = "file"` 且目录里还没有 `vault.toml`。
    ///
    /// 升级上来的目录（加密之前写的明文状态）走这条：界面给的第一句口令就是它的口令，所以界面要先
    /// 让人确认一遍。`keystore = "os"` 不吃口令，也就没有「设口令」这回事。
    pub(crate) fn vault_setup_required(&self) -> bool {
        let Ok(profile) = self.profile() else {
            return false;
        };
        let Ok(config) = profile.configuration() else {
            return false;
        };
        if config.node.keystore != meshline_node::config::Keystore::File {
            return false;
        }
        match profile.vault_dir() {
            // 没有元数据**而且**没有密文：这才是第一次启动。元数据丢了、密文还在的目录不能进这一屏：
            // 那句口令会去生成一把新钥匙，而已有的文件会因此永久打不开（`MetadataMissing`）。
            // 读不出目录时按「不是第一次」处理：宁可报原来那条原因，也不引导人去设一句会锁死数据的口令。
            Ok(dir) => {
                !dir.join(METADATA).is_file()
                    && !meshline_node::vault::has_sealed_state(&dir).unwrap_or(true)
            }
            Err(_) => false,
        }
    }

    /// 用界面给的口令解锁本端状态库，并记下来给下一次启动用。
    ///
    /// 两条规矩：
    ///
    /// - `keystore = "os"` 的配置**不认口令**：那份目录要么在密钥库里，要么打不开。这里走只认密钥库的
    ///   那条路，免得一份口令绑定的状态库被当成 OS 绑定的用起来。
    /// - 升级上来的老配置还没有 `vault.toml`：第一次给的这句口令就是这份状态库的口令，边解锁边建库。
    pub(crate) fn unlock(&self, passphrase: &str) -> Result<(), ClientApiError> {
        let profile = self.profile()?;
        let dir = profile.vault_dir()?;
        let vault = match profile.configuration()?.node.keystore {
            meshline_node::config::Keystore::Os => Vault::unlock_keychain_only(&dir)
                .map_err(|error| super::super::error::vault_failure("unlock", &error))?,
            meshline_node::config::Keystore::File => {
                Vault::unlock_or_provision_with_passphrase(&dir, passphrase)
                    .map_err(|error| super::super::error::vault_failure("unlock", &error))?
            }
        };
        if let Ok(mut state) = self.start.lock() {
            state.passphrase = Some(passphrase.to_owned());
            state.vault = Some(vault);
            // 之前那次失败很可能是「锁着」：解锁之后重试一次才是对的。
            state.failure = None;
        }
        Ok(())
    }

    /// 首次启动还没有身份文件时，用它现在这把钥匙造一把。
    ///
    /// 只在**文件不存在**这条路上发生：已有身份永远不动、不覆盖。造身份必须排在解锁之后，因为身份
    /// 文件本身是用状态库的设备密钥封起来的。`meshline-node init-keystore` 是同一件事的命令行版本。
    ///
    /// # Errors
    ///
    /// 配置里没有密钥路径、状态库解不开或身份写不进盘时返回错误。
    pub(crate) fn ensure_identity(&self) -> Result<(), ClientApiError> {
        let profile = self.profile()?;
        let config = profile.configuration()?;
        let Some(key_path) = config.node.key_path() else {
            return Ok(());
        };
        if key_path.exists() {
            return Ok(());
        }
        let vault = self.vault()?;
        let label = config
            .profile_name
            .clone()
            .unwrap_or_else(|| "desktop".to_owned());
        Keystore::create(&vault, &key_path, &label, meshline_node::node::now_ms()).map_err(
            |error| {
                ClientApiError::internal(
                    "unlock",
                    format!("生成本端身份 {} 失败：{error}", key_path.display()),
                )
            },
        )?;
        Ok(())
    }

    /// 解锁好的状态库：已经解过就复用，否则用界面给过的口令，再否则走 OS 密钥库。
    pub(crate) fn vault(&self) -> Result<Vault, ClientApiError> {
        if let Some(vault) = self.start.lock().ok().and_then(|state| state.vault.clone()) {
            return Ok(vault);
        }
        let passphrase = self
            .start
            .lock()
            .ok()
            .and_then(|state| state.passphrase.clone());
        let vault = match passphrase {
            Some(text) => {
                let dir = self.profile()?.vault_dir()?;
                Vault::unlock_or_provision_with_passphrase(&dir, &text)
                    .map_err(|error| super::super::error::vault_failure("unlock", &error))?
            }
            // 没有口令：交给节点自己的解锁路径，身份文件缺失这类更根本的原因先报出来。
            None => Node::unlock_vault(self.profile()?.configuration()?)
                .map_err(|error| super::super::error::start_failure(&error))?,
        };
        if let Ok(mut state) = self.start.lock() {
            state.vault = Some(vault.clone());
        }
        Ok(vault)
    }
}
