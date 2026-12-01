//! 公开构件：一份 TOML，形状与随二进制发布的 `assets/testnet-genesis.toml` 完全一致。
//!
//! 字段顺序固定、一行一个字段，人能直接读、能 diff。这里不含任何秘密：节点靠这份文件启动，所以
//! 它要被复制到每一台节点上。

use std::fs;
use std::path::Path;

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

/// 写一份不是秘密的文件（父目录不存在就建出来）。
pub(super) fn write(path: &Path, what: &'static str, text: String) -> Result<(), CeremonyError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|source| CeremonyError::Io {
            what,
            path: path.display().to_string(),
            source,
        })?;
    }
    fs::write(path, text).map_err(|source| CeremonyError::Io {
        what,
        path: path.display().to_string(),
        source,
    })
}
