// SPDX-License-Identifier: GPL-3.0-or-later
//! 仪式失败的原因。每一条都点名是哪一半材料出了问题。

use crate::NodeError;

/// 一次仪式可能的失败。
#[derive(Debug, thiserror::Error)]
pub enum CeremonyError {
    /// 条目太少：锚点太短，列表就再也改不动。
    #[error(
        "a genesis needs at least {min} bootstrap entries: a shorter anchor leaves no room under the one-third drift budget"
    )]
    TooFewEntries {
        /// 最少条目数。
        min: usize,
    },
    /// 两份输出指向同一个文件：私钥会盖掉公开构件。
    #[error(
        "the public artifact and the secret file are the same path ({path}): the secret would overwrite the artifact"
    )]
    SameDestination {
        /// 那个路径。
        path: String,
    },
    /// 落点是一个符号链接：两种材料会落到同一个真身上。
    #[error("{what} ({path}) is a symlink: write to the file it points at instead")]
    Symlink {
        /// 是哪一份材料。
        what: &'static str,
        /// 那个链接的路径。
        path: String,
    },
    /// 落点是一个目录。
    #[error("{what} ({path}) is a directory: name the file to write")]
    DestinationDirectory {
        /// 是哪一份材料。
        what: &'static str,
        /// 那个目录的路径。
        path: String,
    },
    /// 落点是一份只读的既有文件。
    #[error("{what} ({path}) exists and is read-only: chmod it or name another path")]
    ReadOnly {
        /// 是哪一份材料。
        what: &'static str,
        /// 那个文件的路径。
        path: String,
    },
    /// 构件已经暂存好、私钥也落了盘，却没能放到目标位置（目录消失、权限在过程中变了）。
    #[error(
        "the genesis artifact could not be moved into place at {path}: the secret file {secret} is already written, so a rerun needs --force (or remove that file once you have confirmed no artifact was published)"
    )]
    UnpublishedArtifact {
        /// 构件的目标路径。
        path: String,
        /// 已经写好的私钥文件。
        secret: String,
        /// 底层错误。
        #[source]
        source: std::io::Error,
    },
    /// 私钥文件已经存在：覆盖它就是销毁这个网络的根信任。
    #[error(
        "the secret file {path} already exists; refusing to overwrite the network's root of trust without --force"
    )]
    SecretExists {
        /// 已经存在的路径。
        path: String,
    },
    /// 操作系统随机源不可用。
    #[error("the operating system random source is unavailable")]
    Randomness,
    /// 创世版本拼不起来。
    #[error("cannot assemble the genesis version: {0}")]
    Malformed(#[from] meshline_discovery::DiscoveryError),
    /// 刚拼好的构件按节点的读法解不开（出现时说明编码与校验对不上）。
    #[error("the genesis artifact this ceremony just built does not verify: {0}")]
    Unverified(#[from] NodeError),
    /// 写盘失败。
    #[error("cannot write {what} at {path}: {source}")]
    Io {
        /// 正在写的哪一半材料。
        what: &'static str,
        /// 目标路径。
        path: String,
        /// 底层错误。
        #[source]
        source: std::io::Error,
    },
}
