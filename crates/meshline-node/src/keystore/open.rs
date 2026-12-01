//! 密钥文件的打开与创建。
//!
//! 打开时检查四件事：文件存在、权限不比 `0600` 宽、内容能被设备密钥解开、解出来是合法的密钥文件。
//! 创建同样封盘：盘上从头到尾没有种子的明文。已存在的文件不会被覆盖——一次手滑的重复初始化不该
//! 换掉一个人的身份。

use std::fs;
use std::path::{Path, PathBuf};

use meshline_crypto::{DeviceKeys, Identity, Seed};

use super::Keystore;
use super::file::{
    KEYSTORE_VERSION, KeystoreError, KeystoreFile, permissions_mode, random_array, random_seed,
    seed_bytes,
};
use crate::hex;
use crate::vault::Vault;

impl Keystore {
    /// 打开既有密钥文件。
    ///
    /// # Errors
    ///
    /// 文件不存在、权限过宽、解不开（钥匙不对或被改过）或内容损坏时返回错误。
    pub fn open(vault: &Vault, path: &Path) -> Result<Self, KeystoreError> {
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
        let bytes = vault.read(path)?.ok_or_else(|| KeystoreError::Missing {
            path: display.clone(),
        })?;
        let text = String::from_utf8(bytes).map_err(|_| KeystoreError::Malformed {
            path: display.clone(),
            reason: "the decrypted keystore is not UTF-8".to_owned(),
        })?;
        Self::from_text(path.to_path_buf(), &text)
    }

    /// 生成一份新密钥文件，权限从创建那一刻起就是 `0600`，内容当场封盘。
    ///
    /// # Errors
    ///
    /// 随机源不可用、文件已存在或写入失败时返回错误。已存在的文件不会被覆盖。
    pub fn create(
        vault: &Vault,
        path: &Path,
        label: &str,
        issued_at_ms: u64,
    ) -> Result<Self, KeystoreError> {
        let display = path.display().to_string();
        if fs::symlink_metadata(path).is_ok() {
            return Err(KeystoreError::Io {
                path: display.clone(),
                source: std::io::Error::new(
                    std::io::ErrorKind::AlreadyExists,
                    "the keystore already exists; it will not be replaced",
                ),
            });
        }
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
        vault.publish(path, text.as_bytes())?;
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
