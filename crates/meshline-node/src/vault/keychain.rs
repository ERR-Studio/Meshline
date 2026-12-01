// SPDX-License-Identifier: GPL-3.0-or-later
//! OS 密钥库：Linux Secret Service、macOS Keychain、Windows Credential Manager。
//!
//! 设备密钥从不落文件。有密钥库的平台把它放进去；没有的平台上 [`super::metadata`] 退回口令。
//! 这里只做三件事：查、存、把「这台机器没有密钥库」和「条目不见了」分开——前者是回退口令的依据，
//! 后者是一条必须让人看见的错误，因为那意味着这份 `data_dir` 再也打不开了。

use std::path::Path;

use super::error::VaultError;
use super::state_key::StateKey;
use crate::hex;

/// 密钥库里的服务名。同一用户在服务名下的每份 `data_dir` 各占一个条目。
const SERVICE: &str = "meshline.vault";

const ACCOUNT_CONTEXT: &str = "meshline.vault.account.v1";

/// 一次查找的结果。三种状态的区别是这一层存在的理由。
pub(super) enum Lookup {
    /// 找到了。
    Found(StateKey),
    /// 这台机器有密钥库，但条目还没有（首次运行）。
    Absent,
    /// 这台机器没有可用的密钥库（无 D-Bus 会话、无 Secret Service、非受支持的平台）。
    Unavailable(String),
}

/// 一份 `data_dir` 在密钥库里的条目账号。
///
/// 由目录路径派生：同一台机器上跑两个节点，各自的设备密钥不会互相覆盖。
#[must_use]
pub(super) fn account_for(dir: &Path) -> String {
    let digest =
        meshline_crypto::hash::digest(ACCOUNT_CONTEXT, &[dir.to_string_lossy().as_bytes()]);
    format!("data-{}", hex::encode(&digest.as_bytes()[..12]))
}

/// 查一份 `data_dir` 的设备密钥。
pub(super) fn load(account: &str) -> Lookup {
    let entry = match keyring::Entry::new(SERVICE, account) {
        Ok(entry) => entry,
        Err(error) => return Lookup::Unavailable(error.to_string()),
    };
    match entry.get_password() {
        Ok(secret) => match parse(&secret) {
            Some(key) => Lookup::Found(key),
            // 条目在、内容不是一把密钥：这是坏掉的状态，不是「没有」。
            None => {
                Lookup::Unavailable("the keychain entry does not hold a 32-byte key".to_owned())
            }
        },
        Err(keyring::Error::NoEntry) => Lookup::Absent,
        Err(error) => Lookup::Unavailable(error.to_string()),
    }
}

/// 把一把新生成的设备密钥写进密钥库。
///
/// # Errors
///
/// 密钥库不可用或写入失败时返回 [`VaultError::Keyring`]。
pub(super) fn store(account: &str, key: &StateKey) -> Result<(), VaultError> {
    let entry = keyring::Entry::new(SERVICE, account).map_err(|error| VaultError::Keyring {
        reason: error.to_string(),
    })?;
    entry
        .set_password(&hex::encode(key.expose()))
        .map_err(|error| VaultError::Keyring {
            reason: error.to_string(),
        })
}

fn parse(secret: &str) -> Option<StateKey> {
    let bytes = hex::decode(secret).ok()?;
    let bytes: [u8; StateKey::LEN] = bytes.try_into().ok()?;
    Some(StateKey::from_bytes(bytes))
}
