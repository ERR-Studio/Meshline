// SPDX-License-Identifier: GPL-3.0-or-later
//! 升级迁移：旧版本留下的明文状态在第一次启动时逐份封盘。
//!
//! 排在身份之前，因为身份密钥文件本身也要被封上。

use std::path::Path;

use crate::config::NodeConfig;
use crate::error::NodeError;
use crate::vault::{Plan, Vault, migrate};

/// 升级之后第一次启动：把旧版本留下的明文状态逐份封盘。
///
/// 一次一个文件、原子替换；失败即停，出错的那份保持原样可读。幂等：已经封过的文件被跳过。
pub(super) fn seal_legacy(
    vault: &Vault,
    config: &NodeConfig,
    key_path: &Path,
) -> Result<(), NodeError> {
    let sealed = migrate(
        vault.key(),
        &Plan {
            keystore: key_path.to_path_buf(),
            contacts: config.node.contacts_path(),
            data_dir: vault.dir().to_path_buf(),
        },
    )?;
    if sealed > 0 {
        eprintln!("meshline node: sealed {sealed} plaintext state file(s) with the vault key");
    }
    Ok(())
}
