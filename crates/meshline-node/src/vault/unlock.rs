// SPDX-License-Identifier: GPL-3.0-or-later
//! 解锁与首次建库：设备密钥从哪来。
//!
//! 首次运行在这里决定来源：有密钥库就生成一把设备密钥放进密钥库；没有就问一次新口令，用 Argon2id
//! 派生。两条都不会悄悄降级成「明文落盘」——那是 [`super`] 的硬规则。
//!
//! 三条失败必须分得开：口令错（要重问）、文件坏（真坏了）、密钥库条目不在（这份 `data_dir` 换了机器）。

use std::path::Path;

use super::error::VaultError;
use super::keychain::{self, Lookup};
use super::metadata::{KeySourceFile, Meta, malformed, meta_for, read, verify, write};
use super::passphrase::{self, Kdf};
use super::state_key::StateKey;

/// 解锁一份既有 `data_dir`，或在首次运行时建一份新的设备密钥。
///
/// `keychain_only` 来自配置的 `keystore = "os"`：那种配置下没有密钥库就直接失败，不退回口令。
pub(crate) fn open_or_provision(dir: &Path, keychain_only: bool) -> Result<StateKey, VaultError> {
    match read(dir)? {
        Some(meta) => unlock(dir, &meta, keychain_only),
        None => provision(dir, keychain_only),
    }
}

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

fn unlock(dir: &Path, meta: &Meta, keychain_only: bool) -> Result<StateKey, VaultError> {
    match meta.source {
        KeySourceFile::Passphrase if keychain_only => Err(VaultError::Keyring {
            reason:
                "this data directory is bound to a passphrase and `keystore = \"os\"` forbids that"
                    .to_owned(),
        }),
        KeySourceFile::Keychain => match keychain::load(&meta.account) {
            Lookup::Found(key) => {
                verify(dir, &key, meta)?;
                Ok(key)
            }
            // 条目不在，或者这台机器根本没有可用的密钥库：两种都不退回口令——口令从来没有为这份
            // `data_dir` 设置过，问也问不出对的钥匙。
            Lookup::Absent => Err(VaultError::KeyMissing {
                dir: dir.display().to_string(),
                account: meta.account.clone(),
            }),
            Lookup::Unavailable(reason) => Err(VaultError::Keyring { reason }),
        },
        KeySourceFile::Passphrase => {
            let kdf = meta
                .kdf
                .as_ref()
                .ok_or_else(|| malformed(dir, "no kdf parameters"))?;
            let text = passphrase::prompt_existing()?;
            let key = passphrase::derive(&text, &kdf.parse(dir)?)?;
            verify(dir, &key, meta)?;
            Ok(key)
        }
    }
}

fn provision(dir: &Path, keychain_only: bool) -> Result<StateKey, VaultError> {
    // 有密文、没有元数据：元数据丢了。此时再生成一把钥匙只会把已有文件永久锁死，所以拒绝。
    if crate::vault::migrate::has_sealed(dir)? {
        return Err(VaultError::MetadataMissing {
            dir: dir.display().to_string(),
        });
    }
    let account = keychain::account_for(dir);
    match keychain::load(&account) {
        Lookup::Found(key) => {
            // 上一次写元数据失败，但密钥库条目已经写进去了：复用同一把，不换钥匙。
            write(
                dir,
                &meta_for(KeySourceFile::Keychain, account, &key, None)?,
            )?;
            Ok(key)
        }
        Lookup::Absent => {
            let key = StateKey::generate()?;
            if keychain::store(&account, &key).is_ok() {
                write(
                    dir,
                    &meta_for(KeySourceFile::Keychain, account, &key, None)?,
                )?;
                return Ok(key);
            }
            passphrase_vault(dir, &account, keychain_only)
        }
        Lookup::Unavailable(_) => passphrase_vault(dir, &account, keychain_only),
    }
}

fn passphrase_vault(
    dir: &Path,
    account: &str,
    keychain_only: bool,
) -> Result<StateKey, VaultError> {
    if keychain_only {
        return Err(VaultError::Keyring {
            reason: "this host has no usable OS keychain and `keystore = \"os\"` forbids the passphrase fallback".to_owned(),
        });
    }
    let text = passphrase::prompt_new()?;
    let kdf = Kdf::fresh()?;
    let key = passphrase::derive(&text, &kdf)?;
    write(
        dir,
        &meta_for(
            KeySourceFile::Passphrase,
            account.to_owned(),
            &key,
            Some(&kdf),
        )?,
    )?;
    Ok(key)
}
