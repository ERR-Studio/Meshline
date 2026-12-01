// SPDX-License-Identifier: GPL-3.0-or-later
//! 调用方已经拿到口令时的解锁与建库：界面、初始化脚本、端到端测试走这里。
//!
//! 与 [`super::unlock`] 的区别只有一个：不弹终端提示。派生的参数集、检查值核对与错误类型完全一样，
//! 所以「口令错了」在这些入口上仍是同一个 [`VaultError::WrongPassphrase`]。

use std::path::Path;

use super::error::VaultError;
use super::keychain;
use super::metadata::{KeySourceFile, malformed, meta_for, read, verify, write};
use super::passphrase::{self, Kdf};
use super::state_key::StateKey;

/// 用给定的口令就地建一份新的状态库：非交互环境的首次运行（初始化脚本、端到端测试）。
///
/// # Errors
///
/// 这个目录里已经有状态库、有封过的密文却没有元数据、口令太短，或写不成元数据时返回错误。
pub(crate) fn provision_with_passphrase(
    dir: &Path,
    passphrase: &str,
) -> Result<StateKey, VaultError> {
    if read(dir)?.is_some() {
        return Err(malformed(dir, "a vault already exists in this directory"));
    }
    if crate::vault::migrate::has_sealed(dir)? {
        return Err(VaultError::MetadataMissing {
            dir: dir.display().to_string(),
        });
    }
    if passphrase.chars().count() < passphrase::MIN_CHARS {
        return Err(VaultError::PassphraseRequired {
            reason: format!(
                "the vault passphrase is shorter than {} characters",
                passphrase::MIN_CHARS
            ),
        });
    }
    let account = keychain::account_for(dir);
    let kdf = Kdf::fresh()?;
    let key = passphrase::derive(passphrase, &kdf)?;
    write(
        dir,
        &meta_for(KeySourceFile::Passphrase, account, &key, Some(&kdf))?,
    )?;
    Ok(key)
}

/// 用调用方给的口令解锁；这个目录还没有状态库时，就地把这一份建出来。
///
/// 界面走这条：升级上来的老配置没有 `vault.toml`，用户第一次解锁时给的口令就是这份状态库的口令。
/// 有密文却没有元数据时仍然拒绝——那不是「首次运行」，是元数据丢了。
///
/// # Errors
///
/// 口令不对、口令太短、目录里有密文却没有元数据，或写不成元数据时返回错误。
pub(crate) fn unlock_or_provision_with_passphrase(
    dir: &Path,
    passphrase: &str,
) -> Result<StateKey, VaultError> {
    if read(dir)?.is_some() {
        return with_passphrase(dir, passphrase);
    }
    provision_with_passphrase(dir, passphrase)
}

/// 用调用方给的口令解锁（界面拿到的口令走这条路，不经过终端提示）。
pub(crate) fn with_passphrase(dir: &Path, passphrase: &str) -> Result<StateKey, VaultError> {
    let meta = read(dir)?.ok_or_else(|| VaultError::MetadataMissing {
        dir: dir.display().to_string(),
    })?;
    if meta.source != KeySourceFile::Passphrase {
        return Err(VaultError::KeyMissing {
            dir: dir.display().to_string(),
            account: meta.account.clone(),
        });
    }
    let kdf = meta
        .kdf
        .as_ref()
        .ok_or_else(|| malformed(dir, "no kdf parameters"))?;
    let key = passphrase::derive(passphrase, &kdf.parse(dir)?)?;
    verify(dir, &key, &meta)?;
    Ok(key)
}
