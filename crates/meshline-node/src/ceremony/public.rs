// SPDX-License-Identifier: GPL-3.0-or-later
//! 公开构件：一份 TOML，形状与随二进制发布的 `assets/testnet-genesis.toml` 完全一致。
//!
//! 字段顺序固定、一行一个字段，人能直接读、能 diff。这里不含任何秘密：节点靠这份文件启动，所以
//! 它要被复制到每一台节点上。

use std::fs;
use std::path::{Path, PathBuf};

use super::CeremonyError;
use crate::node::genesis::Artifact;

/// 公开构件里的 `artifact` 标识，只供人读。
pub(super) const ARTIFACT_LABEL: &str = "meshline-genesis";

/// 公开构件里的 `note`：说清这份材料是什么，装配层会把它原样打进日志。
pub(super) const ARTIFACT_NOTE: &str = "production genesis. The seven genesis keys are held as single shares by one custodian (ADR-0012 §5, raiot, 2026-12-01); the 4-of-7 threshold is unchanged. The matching private keys exist only in the secret file this ceremony wrote and are never read at runtime.";

/// 公开构件的文本。
pub(super) fn render(artifact: &Artifact) -> String {
    let keys = artifact
        .genesis_keys
        .iter()
        .map(|key| format!("\"{key}\""))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "artifact = \"{}\"\nnote = \"{}\"\npublication = \"{}\"\ngenesis_keys = [{keys}]\n",
        artifact.artifact, artifact.note, artifact.publication
    )
}

/// 把构件写到目标旁边的一份临时文件，返回它的路径。
///
/// 先暂存再落位，是为了让「构件写不出去」在**私钥落盘之前**就发生：`--public` 指向一个目录、一份
/// 只读文件或一个不可写的目录时，仪式应当在那之前失败，而不是先把七把密钥写进磁盘、再回来报错。
pub(super) fn stage(path: &Path, text: String) -> Result<PathBuf, CeremonyError> {
    let staged = temporary(path);
    fs::write(&staged, text).map_err(|source| CeremonyError::Io {
        what: "the public genesis artifact",
        path: staged.display().to_string(),
        source,
    })?;
    Ok(staged)
}

/// 把暂存的构件原子地放到目标位置。
///
/// 这一步在私钥落盘之后，所以它失败时的错误要说清接下来该怎么办：带 `--force` 重跑。
pub(super) fn publish(staged: &Path, path: &Path, secret: &Path) -> Result<(), CeremonyError> {
    fs::rename(staged, path).map_err(|source| {
        let _ = fs::remove_file(staged);
        CeremonyError::UnpublishedArtifact {
            path: path.display().to_string(),
            secret: secret.display().to_string(),
            source,
        }
    })
}

fn temporary(path: &Path) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!(".{name}.{}.tmp", std::process::id()))
}
