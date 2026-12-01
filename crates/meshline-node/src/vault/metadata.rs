// SPDX-License-Identifier: GPL-3.0-or-later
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
pub(super) struct Meta {
    schema_version: u32,
    pub(super) source: KeySourceFile,
    pub(super) account: String,
    check: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) kdf: Option<KdfFile>,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum KeySourceFile {
    Keychain,
    Passphrase,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct KdfFile {
    salt: String,
    m_cost_kib: u32,
    t_cost: u32,
    p_cost: u32,
}

impl KdfFile {
    pub(super) fn of(kdf: &Kdf) -> Self {
        Self {
            salt: hex::encode(&kdf.salt),
            m_cost_kib: kdf.m_cost_kib,
            t_cost: kdf.t_cost,
            p_cost: kdf.p_cost,
        }
    }

    pub(super) fn parse(&self, dir: &Path) -> Result<Kdf, VaultError> {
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

pub(super) fn meta_for(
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
pub(super) fn verify(dir: &Path, key: &StateKey, meta: &Meta) -> Result<(), VaultError> {
    let check = hex::decode(&meta.check).map_err(|_| malformed(dir, "check is not hex"))?;
    match key.open_record(CHECK_PURPOSE, &check) {
        Ok(plain) if plain == CHECK_PLAINTEXT => Ok(()),
        Ok(_) => Err(malformed(dir, "the check value decrypts to something else")),
        Err(_) => Err(VaultError::WrongPassphrase {
            dir: dir.display().to_string(),
        }),
    }
}

pub(super) fn read(dir: &Path) -> Result<Option<Meta>, VaultError> {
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

pub(super) fn write(dir: &Path, meta: &Meta) -> Result<(), VaultError> {
    let text = toml::to_string(meta).map_err(|error| malformed(dir, &error.to_string()))?;
    file::publish_raw(&path_in(dir), text.as_bytes())
}

pub(super) fn malformed(dir: &Path, reason: &str) -> VaultError {
    VaultError::Malformed {
        path: path_in(dir).display().to_string(),
        reason: reason.to_owned(),
    }
}
