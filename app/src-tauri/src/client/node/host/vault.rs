// SPDX-License-Identifier: GPL-3.0-or-later
//! 宿主对「本端状态库锁着」这件事的处理：解锁、记住钥匙、把解锁的失败翻译成界面的两类提示。
//!
//! 设备密钥来自 OS 密钥库时这里什么都不用做：节点自己去取。没有密钥库的机器上，界面必须问一次
//! 口令（`unlock`），之后每次启动节点都带着它。口令错了返回 `vault-locked`，界面据此重问，而不是
//! 把「锁着」显示成「数据坏了」。

use meshline_node::Node;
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
            Ok(dir) => !dir.join(METADATA).is_file(),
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
