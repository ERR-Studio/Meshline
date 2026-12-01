//! 盘上布局与原子发布。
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
//! 发布是「同目录临时名 → fsync → rename → fsync 目录」：一次崩溃之后，读者要么看到旧的完整
//! 文件，要么什么都看不到；半截的临时文件既不会被当成分片，也不会计入任何账。

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use meshline_core::{BlobId, NodeId};

use crate::store::ShardKey;

/// 分片文件的后缀。
pub(crate) const SHARD_EXT: &str = "shard";

/// 临时文件后缀：它永远不是分片，扫描也永远不数它。
pub(crate) const TEMP_EXT: &str = "tmp";

/// 临时名的唯一化序号（同一进程内）。
static TEMP_SERIAL: AtomicU64 = AtomicU64::new(0);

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

/// 建好仓库根目录，并把它的目录项落下去。
///
/// 只 `create_dir_all` 不 fsync，掉电之后这个目录本身可能不存在——那就等于它下面所有的分片
/// 一起没了，而本端早已回过「已落盘」。
///
/// # Errors
///
/// 目录建不起来或 fsync 失败时返回错误。
pub(crate) fn ensure_root(root: &Path) -> io::Result<()> {
    if root.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(root)?;
    sync_dir(root)?;
    match root.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => sync_dir(parent),
        _ => Ok(()),
    }
}

/// 建好一片分片的目录，并把**新建的每一层**目录项都落下去。
///
/// `root/所有者/对象` 这三层里，只 fsync 最里面那层是不够的：上一层里「有这个子目录」这条记录
/// 本身也在缓存里。掉电之后中间一层消失，分片就凭空丢了——而写路径已经答过成功。
fn ensure_dirs(root: &Path, leaf: &Path) -> io::Result<()> {
    if leaf.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(leaf)?;
    let mut current = leaf.to_path_buf();
    loop {
        sync_dir(&current)?;
        if current == root {
            return Ok(());
        }
        match current.parent() {
            Some(parent) if parent.starts_with(root) => current = parent.to_path_buf(),
            // 仓库根自己的目录项在 [`ensure_root`] 里已经落过。
            _ => return Ok(()),
        }
    }
}

/// 原子发布一段字节到 `path`：同目录临时名写完 fsync，再 rename，最后 fsync 目录。
///
/// `root` 是仓库根目录：新建的目录层要逐层落盘，见 [`ensure_dirs`]。
///
/// # Errors
///
/// 目录建不起来、写不进去、fsync 失败或 rename 失败时返回错误；临时文件会被删掉，目标位置
/// 保持原样（要么是旧的完整文件，要么什么都没有）。
pub(crate) fn publish(root: &Path, path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other("a shard path has no parent directory"))?;
    ensure_dirs(root, dir)?;
    let serial = TEMP_SERIAL.fetch_add(1, Ordering::Relaxed);
    let temp = dir.join(format!(".{}.{serial}.{TEMP_EXT}", std::process::id()));
    match write_and_sync(&temp, bytes).and_then(|()| fs::rename(&temp, path)) {
        Ok(()) => sync_dir(dir),
        Err(error) => {
            let _ = fs::remove_file(&temp);
            Err(error)
        }
    }
}

fn write_and_sync(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

/// 读回一个分片；文件不存在给 `None`。
pub(crate) fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// 文件长度；不存在给 `None`。
pub(crate) fn size(path: &Path) -> io::Result<Option<u64>> {
    match fs::metadata(path) {
        Ok(meta) => Ok(Some(meta.len())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// 删掉一个分片文件；本来就没有给 `false`。
pub(crate) fn remove(path: &Path) -> io::Result<bool> {
    match fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}
