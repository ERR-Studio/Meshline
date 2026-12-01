//! 启动时的两件「打开盘上的东西」：解锁设备密钥，以及把旧版本的明文状态封盘。
//!
//! 两件都排在身份之前，因为身份密钥本身就是密文。它们失败的方式必须能被区分：锁着（要口令）不是
//! 坏了，明文没迁完也不是「历史是空的」。

use std::path::Path;

use crate::config::{Keystore, NodeConfig};
use crate::error::NodeError;
use crate::vault::{Plan, Vault, migrate};

/// 按配置决定设备密钥从哪来：`keystore = "os"` 只认 OS 密钥库，`file` 允许回退到口令。
///
/// 外壳也走这条：它先解锁，再把 [`Vault`] 交给 `Node::start_with_vault`。这样「身份文件缺失」这条
/// 判断只有一处，界面不会在缺身份时先问一遍口令。
pub(crate) fn open(config: &NodeConfig) -> Result<Vault, NodeError> {
    let dir = config
        .node
        .vault_dir()
        .ok_or_else(|| NodeError::unsupported("the state directory", "node.data_dir"))?;
    // 身份文件不存在时先报这条：缺身份是更根本的原因，先问一次口令再告诉人「缺身份」只会绕远路。
    if let Some(key_path) = config.node.key_path()
        && std::fs::metadata(&key_path).is_err()
    {
        return Err(crate::keystore::KeystoreError::Missing {
            path: key_path.display().to_string(),
        }
        .into());
    }
    let vault = match config.node.keystore {
        Keystore::Os => Vault::unlock_keychain_only(&dir)?,
        Keystore::File => Vault::unlock(&dir)?,
    };
    Ok(vault)
}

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
