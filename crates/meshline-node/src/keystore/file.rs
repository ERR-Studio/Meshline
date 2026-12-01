// SPDX-License-Identifier: GPL-3.0-or-later
//! 密钥文件的格式、错误与读写辅助。
//!
//! 文件是 TOML：人能读、能备份、能对比。里面只有种子，没有任何可直接使用的签名密钥。

use std::fs::{self, OpenOptions};

use meshline_crypto::Seed;
use serde::{Deserialize, Serialize};

use crate::hex;

/// 密钥文件的失败原因。
#[derive(Debug, thiserror::Error)]
pub enum KeystoreError {
    /// 文件不存在。节点不会自己造一份身份。
    #[error("keystore {path} does not exist; run `meshline init-keystore --config <file>` once")]
    Missing {
        /// 期望存在的路径。
        path: String,
    },
    /// 权限过宽。
    #[error(
        "keystore {path} is mode {mode:o}; it must not be readable by group or others (chmod 600)"
    )]
    Permissions {
        /// 文件路径。
        path: String,
        /// 当前权限位。
        mode: u32,
    },
    /// 内容不是合法的密钥文件。
    #[error("keystore {path} is malformed: {reason}")]
    Malformed {
        /// 文件路径。
        path: String,
        /// 具体原因。
        reason: String,
    },
    /// 读写失败。
    #[error("cannot use keystore {path}: {source}")]
    Io {
        /// 文件路径。
        path: String,
        /// 底层错误。
        #[source]
        source: std::io::Error,
    },
}

/// 使用者可读写的权限位。
const SECRET_MODE: u32 = 0o600;

/// 密钥文件的格式版本。
pub(super) const KEYSTORE_VERSION: u32 = 1;

/// 磁盘上的身份材料。
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct KeystoreFile {
    pub(super) schema_version: u32,
    pub(super) identity_seed: String,
    pub(super) device_seed: String,
    pub(super) node_seed: String,
    pub(super) device_label: String,
    pub(super) device_issued_at_ms: u64,
    pub(super) device_nonce: String,
}

pub(super) fn seed_bytes(
    path: &str,
    field: &'static str,
    text: &str,
) -> Result<[u8; Seed::LEN], KeystoreError> {
    let bytes = hex::decode(text).map_err(|_| KeystoreError::Malformed {
        path: path.to_owned(),
        reason: format!("{field} is not hex"),
    })?;
    bytes.try_into().map_err(|_| KeystoreError::Malformed {
        path: path.to_owned(),
        reason: format!("{field} must be {} bytes", Seed::LEN),
    })
}

pub(super) fn random_seed() -> Result<[u8; Seed::LEN], KeystoreError> {
    random_array()
}

pub(super) fn random_array<const N: usize>() -> Result<[u8; N], KeystoreError> {
    let mut bytes = [0_u8; N];
    getrandom::fill(&mut bytes).map_err(|_| KeystoreError::Malformed {
        path: "<random source>".to_owned(),
        reason: "the operating system random source is unavailable".to_owned(),
    })?;
    Ok(bytes)
}

#[cfg(unix)]
pub(super) fn permissions_mode(metadata: &fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o777
}

#[cfg(not(unix))]
pub(super) fn permissions_mode(_metadata: &fs::Metadata) -> u32 {
    // Windows 没有 POSIX 权限位；ACL 校验需要平台绑定，尚未接入（报告里已记这条欠账）。
    SECRET_MODE
}

#[cfg(unix)]
pub(super) fn set_secret_mode(options: &mut OpenOptions) {
    use std::os::unix::fs::OpenOptionsExt;
    options.mode(SECRET_MODE);
}

#[cfg(not(unix))]
pub(super) fn set_secret_mode(_options: &mut OpenOptions) {}
