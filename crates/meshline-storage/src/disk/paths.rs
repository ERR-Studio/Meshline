// SPDX-License-Identifier: GPL-3.0-or-later
//! 路径怎么从寻址键推出来。
//!
//! 一个分片一个文件，路径完全由**已有的寻址键**推出来，不做任何映射表：
//!
//! ```text
//! <root>/<所有者 NodeId 十六进制>/<对象 BlobId 十六进制>/<世代8><条带4><序号4>.shard
//! ```
//!
//! 所有者那一层来自远端服务既有的名字空间规则（分片记在**送来它的那个对端**名下），世代在
//! 文件名里，所以改参之后新旧两套分片互不覆盖，ADR-0005 的保留期是真的。
//!
//! 反方向的 [`parse`] 是扫描的唯一入口：盘上的文件名能不能读回一个寻址键，由它说了算。

use std::path::{Path, PathBuf};

use meshline_core::{BlobId, NodeId};

use crate::store::ShardKey;

/// 分片文件的后缀。
pub(crate) const SHARD_EXT: &str = "shard";

/// 临时文件后缀：它永远不是分片，扫描也永远不数它。
pub(crate) const TEMP_EXT: &str = "tmp";

fn hex_of(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    if text.len() != N * 2 {
        return None;
    }
    let mut out = [0_u8; N];
    for (slot, pair) in out.iter_mut().zip(text.as_bytes().chunks_exact(2)) {
        *slot = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(out)
}

/// 分片文件的文件名（不含目录）。
pub(crate) fn file_name(key: &ShardKey) -> String {
    format!(
        "{:08x}{:04x}{:04x}.{SHARD_EXT}",
        key.generation, key.stripe, key.index
    )
}

/// 一个分片的完整路径。
pub(crate) fn shard_path(root: &Path, owner: &NodeId, key: &ShardKey) -> PathBuf {
    root.join(hex_of(owner.as_bytes()))
        .join(hex_of(key.blob.as_bytes()))
        .join(file_name(key))
}

/// 从一个分片路径还原所有者与寻址键；不是分片文件的路径给 `None`。
pub(crate) fn parse(path: &Path, root: &Path) -> Option<(NodeId, ShardKey)> {
    let relative = path.strip_prefix(root).ok()?;
    let parts = relative
        .iter()
        .map(|part| part.to_str())
        .collect::<Option<Vec<_>>>()?;
    let [owner, blob, file] = parts.as_slice() else {
        return None;
    };
    let owner = NodeId::from_bytes(unhex::<{ NodeId::LEN }>(owner)?);
    let blob = BlobId::from_bytes(unhex::<{ BlobId::LEN }>(blob)?);
    let stem = file.strip_suffix(&format!(".{SHARD_EXT}"))?;
    if stem.len() != 16 || !stem.is_char_boundary(16) {
        return None;
    }
    Some((
        owner,
        ShardKey::new(
            blob,
            u32::from_str_radix(stem.get(0..8)?, 16).ok()?,
            u16::from_str_radix(stem.get(8..12)?, 16).ok()?,
            u16::from_str_radix(stem.get(12..16)?, 16).ok()?,
        ),
    ))
}
