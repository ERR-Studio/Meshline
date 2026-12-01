//! `vault.toml`：设备密钥从哪来，以及解锁时要核对什么。
//!
//! 这个文件本身**不含密钥**，也不含口令。它只记三件事：来源（OS 密钥库 / 口令）、密钥库条目账号、
//! 一段用设备密钥封起来的检查值。检查值让「口令错了」和「文件坏了」在第一次解锁时就分得开。
//!
//! 首次运行在这里决定来源：有密钥库就生成一把设备密钥放进密钥库；没有就问一次新口令，用 Argon2id
//! 派生。两条都不会悄悄降级成「明文落盘」——那是 [`super`] 的硬规则。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::error::VaultError;
use super::file;
use super::keychain::{self, Lookup};
use super::passphrase::{self, Kdf};
use super::state_key::StateKey;
use crate::hex;

/// 元数据文件名。
pub(super) const FILE_NAME: &str = "vault.toml";

const VERSION: u32 = 1;
const CHECK_PURPOSE: &str = "vault.toml";
const CHECK_PLAINTEXT: &[u8] = b"meshline.vault.check.v1";

/// 元数据文件。
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Meta {
    schema_version: u32,
    source: KeySourceFile,
    account: String,
    check: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kdf: Option<KdfFile>,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum KeySourceFile {
    Keychain,
    Passphrase,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct KdfFile {
    salt: String,
    m_cost_kib: u32,
    t_cost: u32,
    p_cost: u32,
}

impl KdfFile {
    fn of(kdf: &Kdf) -> Self {
        Self {
            salt: hex::encode(&kdf.salt),
            m_cost_kib: kdf.m_cost_kib,
            t_cost: kdf.t_cost,
            p_cost: kdf.p_cost,
        }
    }

    fn parse(&self, dir: &Path) -> Result<Kdf, VaultError> {
        let salt = hex::decode(&self.salt).map_err(|_| malformed(dir, "kdf.salt is not hex"))?;
        let salt: [u8; passphrase::SALT_LEN] = salt
            .try_into()
            .map_err(|_| malformed(dir, "kdf.salt must be 16 bytes"))?;
        Ok(Kdf {
            salt,
            m_cost_kib: self.m_cost_kib,
            t_cost: self.t_cost,
            p_cost: self.p_cost,
        })
    }
}

/// 元数据文件的路径。
#[must_use]
pub(crate) fn path_in(dir: &Path) -> PathBuf {
    dir.join(FILE_NAME)
}

/// 解锁一份既有 `data_dir`，或在首次运行时建一份新的设备密钥。
///
/// `keychain_only` 来自配置的 `keystore = "os"`：那种配置下没有密钥库就直接失败，不退回口令。
pub(crate) fn open_or_provision(dir: &Path, keychain_only: bool) -> Result<StateKey, VaultError> {
    match read(dir)? {
        Some(meta) => unlock(dir, &meta),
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
    if super::migrate::has_sealed(dir)? {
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

fn unlock(dir: &Path, meta: &Meta) -> Result<StateKey, VaultError> {
    match meta.source {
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
    if super::migrate::has_sealed(dir)? {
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

fn meta_for(
    source: KeySourceFile,
    account: String,
    key: &StateKey,
    kdf: Option<&Kdf>,
) -> Result<Meta, VaultError> {
    Ok(Meta {
        schema_version: VERSION,
        source,
        account,
        check: hex::encode(&key.seal_record(CHECK_PURPOSE, CHECK_PLAINTEXT)?),
        kdf: kdf.map(KdfFile::of),
    })
}

/// 按检查值核对这把钥匙对不对，「口令错了」与「文件坏了」因此不会混成一条。
fn verify(dir: &Path, key: &StateKey, meta: &Meta) -> Result<(), VaultError> {
    let check = hex::decode(&meta.check).map_err(|_| malformed(dir, "check is not hex"))?;
    match key.open_record(CHECK_PURPOSE, &check) {
        Ok(plain) if plain == CHECK_PLAINTEXT => Ok(()),
        Ok(_) => Err(malformed(dir, "the check value decrypts to something else")),
        Err(_) => Err(VaultError::WrongPassphrase {
            dir: dir.display().to_string(),
        }),
    }
}

fn read(dir: &Path) -> Result<Option<Meta>, VaultError> {
    let path = path_in(dir);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(VaultError::Io {
                what: "reading the vault metadata",
                source,
            });
        }
    };
    let meta: Meta = toml::from_str(&text).map_err(|error| VaultError::Malformed {
        path: path.display().to_string(),
        reason: error.to_string(),
    })?;
    if meta.schema_version != VERSION {
        return Err(malformed(
            dir,
            &format!("schema_version {} is not {VERSION}", meta.schema_version),
        ));
    }
    if meta.source == KeySourceFile::Passphrase && meta.kdf.is_none() {
        return Err(malformed(dir, "source = passphrase without kdf parameters"));
    }
    Ok(Some(meta))
}

fn write(dir: &Path, meta: &Meta) -> Result<(), VaultError> {
    let text = toml::to_string(meta).map_err(|error| malformed(dir, &error.to_string()))?;
    file::publish_raw(&path_in(dir), text.as_bytes())
}

fn malformed(dir: &Path, reason: &str) -> VaultError {
    VaultError::Malformed {
        path: path_in(dir).display().to_string(),
        reason: reason.to_owned(),
    }
}
