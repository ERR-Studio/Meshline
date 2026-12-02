// SPDX-License-Identifier: GPL-3.0-or-later
//! 本端状态的落盘加密（vault）。
//!
//! 节点把消息历史、群记录、频道记录、联系人簿和身份密钥文件都写在 `data_dir` 下。这一层给它们
//! 加一把锁：所有状态文件以 XChaCha20-Poly1305 封盘（ADR-0006 的算法套件），身份密钥文件也在其中。
//! 密钥本身**不落盘**：它来自操作系统密钥库，或者由用户口令经 Argon2id 派生。
//!
//! 威胁模型（防什么、不防什么、什么故意保持明文）、盘上格式、密钥来源与迁移行为，写在
//! `crates/meshline-node/docs/at-rest-encryption.md`。
//!
//! 三条硬规则写在类型里：
//!
//! - 状态文件只能经 [`Vault::publish`] / [`Vault::read`] 出入，调用方碰不到 nonce 与 AAD，也就无法
//!   「忘了加密」。
//! - 钥匙只能来自密钥库或口令（[`Vault::unlock`] 系列）。没有写死的默认钥匙，没有明文降级。
//! - 错钥、篡改、元数据丢失是三条不同的错误：`WrongPassphrase`、`Tampered`、`MetadataMissing`。

mod error;
mod file;
mod format;
mod keychain;
mod metadata;
mod migrate;
mod passphrase;
mod provision;
pub mod source;
mod state_key;
mod unlock;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

pub use error::VaultError;
pub use state_key::StateKey;

pub use migrate::has_sealed_state;

/// 一份已解锁的本端状态库。
///
/// 它只持有内存里的一把设备密钥和 `data_dir`：状态文件的两个入口都在这里，调用方碰不到 nonce 与
/// AAD，也就不可能「忘了加密」。
#[derive(Clone)]
pub struct Vault {
    key: StateKey,
    dir: PathBuf,
}

impl Vault {
    /// 按默认策略解锁（或首次运行时就地建一份）：密钥库优先，没有就退回口令。
    ///
    /// # Errors
    ///
    /// 元数据损坏、密钥库条目缺失、口令不对、终端问不到口令时返回错误。
    pub fn unlock(dir: impl AsRef<Path>) -> Result<Self, VaultError> {
        Self::unlock_with_source(dir, source::Source::Prompt)
    }

    /// 按默认策略解锁，口令由调用方给：`--passphrase-fd` 与界面走这条，不问终端。绑定密钥库的
    /// `data_dir` 仍用密钥库；口令错永远是 [`VaultError::WrongPassphrase`]，与终端那条一致。
    pub fn unlock_with_source(
        dir: impl AsRef<Path>,
        source: source::Source<'_>,
    ) -> Result<Self, VaultError> {
        let dir = dir.as_ref();
        let key = unlock::open_or_provision(dir, false, source)?;
        Ok(Self::with_key(dir, key))
    }

    /// 只认操作系统密钥库（配置 `keystore = "os"`）。
    ///
    /// # Errors
    ///
    /// 这台机器没有可用的密钥库、条目缺失，或元数据绑定的是口令时返回错误。
    pub fn unlock_keychain_only(dir: impl AsRef<Path>) -> Result<Self, VaultError> {
        let dir = dir.as_ref();
        let key = unlock::open_or_provision(dir, true, source::Source::Prompt)?;
        Ok(Self::with_key(dir, key))
    }

    /// 用给定的口令就地建一份新的状态库（初始化脚本与测试用；交互式首次运行走 [`Vault::unlock`]）。
    ///
    /// # Errors
    ///
    /// 目录里已经有状态库、口令太短，或写不成元数据时返回错误。
    pub fn provision_with_passphrase(
        dir: impl AsRef<Path>,
        passphrase: &str,
    ) -> Result<Self, VaultError> {
        let dir = dir.as_ref();
        let key = provision::provision_with_passphrase(dir, passphrase)?;
        Ok(Self::with_key(dir, key))
    }

    /// 用界面上拿到的口令解锁。**不问终端**：外壳把口令递进来，节点自己不弹提示。
    ///
    /// # Errors
    ///
    /// 口令不对、元数据缺失或这份状态库绑定的是密钥库时返回错误。
    pub fn unlock_with_passphrase(
        dir: impl AsRef<Path>,
        passphrase: &str,
    ) -> Result<Self, VaultError> {
        let dir = dir.as_ref();
        let key = provision::with_passphrase(dir, passphrase)?;
        Ok(Self::with_key(dir, key))
    }

    /// 用给定的口令解锁；这个目录还没有状态库时就地把这一份建出来（升级上来的老配置走这条）。
    ///
    /// # Errors
    ///
    /// 口令不对、口令太短、有密文却没有元数据，或写不成元数据时返回错误。
    pub fn unlock_or_provision_with_passphrase(
        dir: impl AsRef<Path>,
        passphrase: &str,
    ) -> Result<Self, VaultError> {
        let dir = dir.as_ref();
        let key = provision::unlock_or_provision_with_passphrase(dir, passphrase)?;
        Ok(Self::with_key(dir, key))
    }

    /// 用一把已知的设备密钥构造（测试与「钥匙已由别处取到」的调用方用）。
    ///
    /// 走这条路不做元数据核对：`vault.toml` 里的检查值只有 [`Vault::unlock`] 系列会看。
    #[must_use]
    pub fn with_key(dir: impl AsRef<Path>, key: StateKey) -> Self {
        Self {
            key,
            dir: dir.as_ref().to_path_buf(),
        }
    }

    /// 状态目录。
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// 设备密钥。派生用途密钥用它，本 crate 之外不应有别的用法。
    #[must_use]
    pub fn key(&self) -> &StateKey {
        &self.key
    }

    /// 读一份状态文件，返回明文；文件不存在就是 `None`。
    ///
    /// # Errors
    ///
    /// 文件不是密文、被改过、或拿错了钥匙时返回错误。
    pub fn read(&self, path: &Path) -> Result<Option<Vec<u8>>, VaultError> {
        file::read(&self.key, path)
    }

    /// 封盘并原子发布一份状态文件。
    ///
    /// # Errors
    ///
    /// 随机源不可用、目录建不起来、写不进去或 fsync/rename 失败时返回错误。
    pub fn publish(&self, path: &Path, plaintext: &[u8]) -> Result<(), VaultError> {
        file::publish(&self.key, path, plaintext)
    }

    /// 封盘并**新建**一份状态文件：目标已存在就失败，绝不覆盖。
    ///
    /// 身份密钥文件走这条：两个并发的 `init-keystore` 不能各自写出一份身份、再让后一个悄悄盖掉前一个。
    ///
    /// # Errors
    ///
    /// 目标已存在、随机源不可用或写不进去时返回错误。
    pub fn publish_new(&self, path: &Path, plaintext: &[u8]) -> Result<(), VaultError> {
        file::publish_new(&self.key, path, plaintext)
    }
}

/// 一份状态文件在密钥派生里的用途名：就是它的文件名。
///
/// 文件名在同一份 `data_dir` 里唯一（历史是 `<会话>.log`，群是 `<群>.group`，频道是
/// `<频道>.channel`），所以用途名足以把密文钉在它自己的槽位上。
pub(crate) fn purpose_of(path: &Path) -> Result<String, VaultError> {
    path.file_name()
        .and_then(|name| name.to_str())
        .map(str::to_owned)
        .ok_or_else(|| VaultError::Malformed {
            path: path.display().to_string(),
            reason: "a state file has no usable file name".to_owned(),
        })
}

/// 迁移入口。
pub(crate) use migrate::{Plan, migrate};

/// 追加式日志的文件头（整份文件布局之外的那一种）。
pub(crate) use format::STREAM_HEADER;

/// 这段字节是不是本层封过的密文。
pub(crate) fn is_sealed_bytes(bytes: &[u8]) -> bool {
    format::is_sealed(bytes)
}
