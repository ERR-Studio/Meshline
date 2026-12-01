// SPDX-License-Identifier: GPL-3.0-or-later
//! 密钥文件的打开与创建。
//!
//! 打开时检查三件事：文件存在、权限不比 `0600` 宽、内容能被解析。创建用 `create_new`，因此
//! 一次手滑的重复初始化不会覆盖现有身份。

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use meshline_crypto::{DeviceKeys, Identity, Seed};

use super::Keystore;
use super::file::{
    KEYSTORE_VERSION, KeystoreError, KeystoreFile, permissions_mode, random_array, random_seed,
    seed_bytes, set_secret_mode,
};
use crate::hex;

impl Keystore {
    /// 打开既有密钥文件。
    ///
    /// # Errors
    ///
    /// 文件不存在、权限过宽、内容损坏或读写失败时返回错误。
    pub fn open(path: &Path) -> Result<Self, KeystoreError> {
        let display = path.display().to_string();
        let metadata = match fs::metadata(path) {
            Ok(metadata) => metadata,
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => {
                return Err(KeystoreError::Missing { path: display });
            }
            Err(source) => {
                return Err(KeystoreError::Io {
                    path: display,
                    source,
                });
            }
        };
        let mode = permissions_mode(&metadata);
        if mode & 0o077 != 0 {
            return Err(KeystoreError::Permissions {
                path: display,
                mode,
            });
        }
        let text = fs::read_to_string(path).map_err(|source| KeystoreError::Io {
            path: display.clone(),
            source,
        })?;
        Self::from_text(path.to_path_buf(), &text)
    }

    /// 生成一份新密钥文件，权限从创建那一刻起就是 `0600`。
    ///
    /// # Errors
    ///
    /// 随机源不可用、文件已存在或写入失败时返回错误。已存在的文件不会被覆盖。
    pub fn create(path: &Path, label: &str, issued_at_ms: u64) -> Result<Self, KeystoreError> {
        let display = path.display().to_string();
        let identity_seed = random_seed()?;
        let device_seed = random_seed()?;
        let node_seed = random_seed()?;
        let nonce: [u8; 16] = random_array()?;
        let file = KeystoreFile {
            schema_version: KEYSTORE_VERSION,
            identity_seed: hex::encode(&identity_seed),
            device_seed: hex::encode(&device_seed),
            node_seed: hex::encode(&node_seed),
            device_label: label.to_owned(),
            device_issued_at_ms: issued_at_ms,
            device_nonce: hex::encode(&nonce),
        };
        let text = toml::to_string(&file).map_err(|error| KeystoreError::Malformed {
            path: display.clone(),
            reason: error.to_string(),
        })?;
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        set_secret_mode(&mut options);
        let mut handle = options.open(path).map_err(|source| KeystoreError::Io {
            path: display.clone(),
            source,
        })?;
        handle
            .write_all(text.as_bytes())
            .and_then(|()| handle.sync_all())
            .map_err(|source| KeystoreError::Io {
                path: display.clone(),
                source,
            })?;
        Self::from_text(path.to_path_buf(), &text)
    }

    fn from_text(path: PathBuf, text: &str) -> Result<Self, KeystoreError> {
        let display = path.display().to_string();
        let file: KeystoreFile =
            toml::from_str(text).map_err(|error| KeystoreError::Malformed {
                path: display.clone(),
                reason: error.to_string(),
            })?;
        if file.schema_version != KEYSTORE_VERSION {
            return Err(KeystoreError::Malformed {
                path: display.clone(),
                reason: format!(
                    "schema_version {} is not {KEYSTORE_VERSION}",
                    file.schema_version
                ),
            });
        }
        let identity_seed = seed_bytes(&display, "identity_seed", &file.identity_seed)?;
        let device_seed = seed_bytes(&display, "device_seed", &file.device_seed)?;
        let node_seed = seed_bytes(&display, "node_seed", &file.node_seed)?;
        let identity = Identity::from_seed(&Seed::from_bytes(identity_seed));
        let device = DeviceKeys::from_seed(&Seed::from_bytes(device_seed));
        let nonce = hex::decode(&file.device_nonce).map_err(|_| KeystoreError::Malformed {
            path: display.clone(),
            reason: "device_nonce is not hex".to_owned(),
        })?;
        let nonce: [u8; 16] = nonce.try_into().map_err(|_| KeystoreError::Malformed {
            path: display.clone(),
            reason: "device_nonce must be 16 bytes".to_owned(),
        })?;
        Ok(Self {
            path,
            identity,
            device,
            device_seed,
            node_seed,
            label: file.device_label,
            issued_at_ms: file.device_issued_at_ms,
            nonce,
        })
    }
}
