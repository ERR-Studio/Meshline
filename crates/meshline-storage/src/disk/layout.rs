// SPDX-License-Identifier: GPL-3.0-or-later
//! 原子发布：同目录临时名 → fsync → rename → fsync 目录。
//!
//! 一次崩溃之后，读者要么看到旧的完整文件，要么什么都看不到；半截的临时文件既不会被当成分片，
//! 也不会计入任何账。路径本身怎么由寻址键推出来，见 [`super::paths`]。

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) use super::paths::{TEMP_EXT, parse, shard_path};

/// 临时名的唯一化序号（同一进程内）。
static TEMP_SERIAL: AtomicU64 = AtomicU64::new(0);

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

/// 建好一片分片的目录，并把**每一层**目录项都落下去。
///
/// `root/所有者/对象` 这三层里，只 fsync 最里面那层是不够的：上一层里「有这个子目录」这条记录
/// 本身也在缓存里。掉电之后中间一层消失，分片就凭空丢了——而写路径已经答过成功。
///
/// 目录已经存在**不**等于它的目录项已经落盘：上一次在这里失败过、或者崩在 create 与 sync 之间，
/// 叶子目录都会在，而上面几层未必。所以这里总是跑整条链，由 [`DurableDirs`] 保证每个目录在一个
/// 进程里只跑一次。
fn ensure_dirs(root: &Path, leaf: &Path) -> io::Result<()> {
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

/// 已经确认「目录项在盘上」的目录。
///
/// 记的是**结果**而不是「我建过它」：一次失败的 sync 不会进这张表，下一次发布还会再跑一遍整条链。
#[derive(Default)]
pub(crate) struct DurableDirs {
    seen: Mutex<BTreeSet<PathBuf>>,
}

impl DurableDirs {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// 保证 `leaf` 到 `root` 的每一层目录项都落了盘。同一个目录在一个进程里只做一次。
    fn ensure(&self, root: &Path, leaf: &Path) -> io::Result<()> {
        if self.seen.lock().is_ok_and(|seen| seen.contains(leaf)) {
            return Ok(());
        }
        ensure_dirs(root, leaf)?;
        if let Ok(mut seen) = self.seen.lock() {
            seen.insert(leaf.to_path_buf());
        }
        Ok(())
    }
}

/// 原子发布一段字节到 `path`：同目录临时名写完 fsync，再 rename，最后 fsync 目录。
///
/// `root` 是仓库根目录，`dirs` 记住哪些目录层已经落过盘，见 [`ensure_dirs`]。
///
/// # Errors
///
/// 目录建不起来、写不进去、fsync 失败或 rename 失败时返回错误；临时文件会被删掉，目标位置
/// 保持原样（要么是旧的完整文件，要么什么都没有）。
pub(crate) fn publish(
    root: &Path,
    dirs: &DurableDirs,
    path: &Path,
    bytes: &[u8],
) -> io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other("a shard path has no parent directory"))?;
    dirs.ensure(root, dir)?;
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
    #[cfg(unix)]
    {
        File::open(dir)?.sync_all()
    }
    #[cfg(not(unix))]
    {
        // Windows 上没有能把「目录里新增或改名的那一条」刷到盘上的受支持操作。目录句柄本身开得
        // 出来（FILE_FLAG_BACKUP_SEMANTICS 加写权限，`custom_flags` 是安全方法），FlushFileBuffers
        // 也会成功；但 MS-FSA 只在文件系统协议层说目录刷写把目录结构落到稳定存储，Win32 侧没有
        // 对应保证，实测也不写那条新目录项。
        //
        // 所以这里不假装做到了：分支留着是为了让写入在 Windows 上能走完，不是因为它做到了那一步。
        // 这条缺口与它的后果记在 `docs/PROJECT-CONSTRAINTS.md` B15；分片仓库因此在 Windows 上答
        // 「不持久」（`FileShardStore::survives_power_loss`），节点随之签 `durable: false`。
        let _ = dir;
        Ok(())
    }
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
