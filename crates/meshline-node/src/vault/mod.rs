//! 本端状态的落盘加密（vault）。
//!
//! 节点把消息历史、群记录、频道记录、联系人簿和身份密钥文件都写在 `data_dir` 下。这一层给它们
//! 加一把锁：所有状态文件以 XChaCha20-Poly1305 封盘（ADR-0006 的算法套件），身份密钥文件也在
//! 其中。密钥本身**不落盘**：它来自操作系统密钥库，或者由用户口令经 Argon2id 派生。
//!
//! # 威胁模型
//!
//! **这一层防的是**：
//!
//! - **离线磁盘窃取**：拿走整台笔记本、拆下硬盘、从备份磁带里翻出一份镜像。没有密钥库条目或口令，
//!   拿到的是密文。
//! - **被复制的 `data_dir`**：整目录拷到另一台机器，`vault.toml` 一起拷走也没用——密钥库条目不
//!   跟着走，口令也只在人脑子里。这正是「一份 `tar` 就能带走全部聊天记录」的堵法。
//! - **云盘/备份同步**：目录被同步到别人看得见的存储上，同步出去的是密文。
//! - **误传到别处的状态文件**：每份密文的附加认证数据里带用途名，一把会话日志的密文换到另一个
//!   文件槽位里打不开。
//!
//! **这一层防不了**：
//!
//! - **一台已经解锁、正在运行的机器**：设备密钥在进程内存里，能读这个进程内存的攻击者（root、
//!   调试器、注入的库）拿得到明文，也拿得到钥匙。
//! - **被攻陷的操作系统**：内核、密钥库守护进程、输入法都能看见明文或口令。
//! - **被键盘记录的口令**：口令从键盘到进程的路径不在本层手里。同理，**屏幕上的明文**也不在本层
//!   范围内。
//! - **同用户的其它进程**：同一账号下的进程可以读密钥库条目、可以 `ptrace`（取决于系统设置）、
//!   可以读 `/proc`。本层不是同机隔离机制。
//! - **删不掉的时间线与体积**：文件大小、修改时间、文件个数仍然可见；本层不隐藏「有过多少会话」。
//!
//! **故意保持明文、以及为什么**：
//!
//! - `config.toml`：节点的角色、路径、端口。它不是通信内容，节点启动时要在解锁之前读到它，而且
//!   运维要能直接看、直接改。
//! - `vault.toml`：来源（密钥库/口令）、条目账号、Argon2id 参数与一段检查值。里面没有密钥也没有
//!   口令；它必须在解锁**之前**就能读，否则连「该问口令还是该查密钥库」都不知道。
//! - 创世公开构件、bootstrap 列表：本来就是公开材料。
//! - 存储服务的分片：进入存储路径之前就已经是端到端密文（规格 §6），再套一层不增加保护，只会让
//!   分片校验与重建变复杂。
//! - 进程日志：只记路径、标识与错误，不记消息正文、密钥或口令。日志被复制的风险由「不记敏感内容」
//!   承担，而不是由加密承担。
//!
//! # 盘上是什么
//!
//! ```text
//! data_dir/
//!   vault.toml              明文：密钥来源、Argon2id 参数、检查值
//!   identity.key            密文：身份种子（TOML 封在密文里）
//!   contacts.toml           密文：联系人簿（TOML 封在密文里）
//!   history/<会话>.log      密文：文件头 + 一条记录一份密文
//!   groups/<群>.group       密文：整份群状态
//!   channels/<频道>.channel 密文：整份频道记录
//! ```
//!
//! 追加式日志是**一条记录一份随机 nonce**，不是整份文件一个 nonce：整份封盘会让每条新消息都要
//! 重写整份日志，把「追加然后 fsync」的耐久语义换成一整份重写。单文件状态（群、频道、联系人、
//! 密钥）则是整份封盘、一个文件一个随机 nonce。
//!
//! # 密钥从哪来
//!
//! 1. 有操作系统密钥库时（Linux Secret Service、macOS Keychain、Windows Credential Manager），
//!    设备密钥就在密钥库里，节点启动时直接取。用户看不到任何提示。
//! 2. 没有密钥库时，回退到口令：Argon2id（19 MiB、t=2、p=1，盐与参数记在 `vault.toml`）派生
//!    设备密钥，启动时在终端问一次。
//! 3. 两条都没有（非交互环境、密钥库条目被删），节点**拒绝启动**并说明原因。不存在「悄悄用一份
//!    固定的钥匙」「悄悄明文落盘」这两条路。
//! 4. 配置 `keystore = "os"` 时只认密钥库：密钥库不可用就失败，不退回口令。

mod error;
mod file;
mod format;
mod keychain;
mod metadata;
mod migrate;
mod passphrase;
mod state_key;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

pub use error::VaultError;
pub use state_key::StateKey;

/// 一份已解锁的本端状态库。
///
/// 它只持有一把内存里的设备密钥和 `data_dir`：读写状态文件的两个入口都在这里，调用方不碰 nonce、
/// 不碰 AAD，也不可能「忘了加密」。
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
        let dir = dir.as_ref();
        let key = metadata::open_or_provision(dir, false)?;
        Ok(Self::with_key(dir, key))
    }

    /// 只认操作系统密钥库（配置 `keystore = "os"`）。
    ///
    /// # Errors
    ///
    /// 这台机器没有可用的密钥库、条目缺失，或元数据绑定的是口令时返回错误。
    pub fn unlock_keychain_only(dir: impl AsRef<Path>) -> Result<Self, VaultError> {
        let dir = dir.as_ref();
        let key = metadata::open_or_provision(dir, true)?;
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
        let key = metadata::provision_with_passphrase(dir, passphrase)?;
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
        let key = metadata::with_passphrase(dir, passphrase)?;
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
