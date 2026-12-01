// SPDX-License-Identifier: GPL-3.0-or-later
//! 落盘加密的失败原因。
//!
//! 每一种都指名「是哪一把钥匙、哪一个文件」出了问题。三条区分是刻意的：
//!
//! - [`VaultError::WrongPassphrase`]：口令不对。**不是**文件损坏，界面要让人重输，而不是提示"数据坏了"。
//! - [`VaultError::Tampered`]：口令（或密钥）是对的，密文本身被改过或被截断。
//! - [`VaultError::KeyMissing`]：这份 `data_dir` 绑在一把 OS 密钥库条目上，而这台机器上没有它。

/// 本端状态落盘加密的失败。
#[derive(Debug, thiserror::Error)]
pub enum VaultError {
    /// 没有 OS 密钥库，也没有终端可以问口令。
    #[error(
        "the vault has no OS keychain entry to unlock it and no passphrase can be asked for: {reason}"
    )]
    PassphraseRequired {
        /// 为什么问不到。
        reason: String,
    },
    /// 口令不对。
    #[error("the vault passphrase for {dir} is wrong; nothing was decrypted")]
    WrongPassphrase {
        /// 数据目录。
        dir: String,
    },
    /// 密钥库条目不见了（换机器、换了用户、条目被删）。
    #[error(
        "the vault in {dir} is bound to the OS keychain entry {account}, which does not exist on this machine; a copied data directory is useless without it"
    )]
    KeyMissing {
        /// 数据目录。
        dir: String,
        /// 期望的条目账号。
        account: String,
    },
    /// 有密文、没有元数据：元数据丢了，不能凭空造一把新钥匙。
    #[error(
        "{dir} holds encrypted state but its vault.toml is gone; refusing to mint a new key that would only lock the existing files away"
    )]
    MetadataMissing {
        /// 数据目录。
        dir: String,
    },
    /// 密文被改过、被截断，或不是这段钥匙能打开的。
    #[error(
        "the sealed state file {path} does not authenticate: it was truncated, edited, or written under another key"
    )]
    Tampered {
        /// 文件路径。
        path: String,
    },
    /// 明文状态文件出现在需要封盘的地方（迁移还没跑）。
    #[error("{path} is not sealed; run the vault migration before reading it")]
    NotSealed {
        /// 文件路径。
        path: String,
    },
    /// OS 密钥库本身报错。
    #[error("the OS keychain could not be used: {reason}")]
    Keyring {
        /// 平台给的原文。
        reason: String,
    },
    /// 元数据或密钥库条目里的内容不合法。
    #[error("vault metadata {path} is malformed: {reason}")]
    Malformed {
        /// 文件路径。
        path: String,
        /// 具体原因。
        reason: String,
    },
    /// 读写在盘上失败。
    #[error("{what}: {source}")]
    Io {
        /// 正在做什么。
        what: &'static str,
        /// 底层错误。
        #[source]
        source: std::io::Error,
    },
    /// 操作系统随机源不可用。
    #[error("the operating system random source is unavailable")]
    Random,
}
