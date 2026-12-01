// SPDX-License-Identifier: GPL-3.0-or-later
//! 两份输出路径的检查：它们是两个不同的文件，并且它们的父目录已经存在。

use std::fs;
use std::path::{Path, PathBuf};

use super::CeremonyError;

/// 两份输出是不是同一个文件：按「父目录的规范路径 + 文件名」比对，符号链接与 `./`、`../` 之类写法
/// 都落在同一个答案上。
///
/// 调用前父目录应当已经建好，否则规范路径拿不到，就只能按字面比——那种情况由 [`prepare_parents`]
/// 之后的第二次检查兜住。
pub(super) fn same_destination(public: &Path, secret: &Path) -> bool {
    key(public) == key(secret) || same_inode(public, secret)
}

/// 两个路径是不是同一个 inode 上的两个硬链接。
///
/// `canonicalize` 只解开符号链接与 `.`/`..`，硬链接的两个名字各有各的写法，所以它答不了这一题：
/// 两份材料要落在同一个 inode 上，只能问文件系统自己。
#[cfg(unix)]
fn same_inode(public: &Path, secret: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let (Ok(one), Ok(two)) = (fs::metadata(public), fs::metadata(secret)) else {
        return false;
    };
    one.dev() == two.dev() && one.ino() == two.ino()
}

#[cfg(not(unix))]
fn same_inode(_public: &Path, _secret: &Path) -> bool {
    // 非 Unix 平台上硬链接的等价判断要平台绑定，尚未接入（报告里已记这条欠账）。
    false
}

/// 拒绝符号链接的落点。
///
/// `fs::write` 与 `rename` 都会跟着链接走，所以「公开构件其实是一个指向私钥文件的链接」这种写法
/// 能让两种材料在同一个真身上先后落地。拒绝链接比猜它指向哪里简单，也更难写错：仪式只有一次，
/// 写到真身上没有任何损失。
pub(super) fn refuse_symlink(path: &Path, what: &'static str) -> Result<(), CeremonyError> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(CeremonyError::Symlink {
            what,
            path: path.display().to_string(),
        }),
        _ => Ok(()),
    }
}

/// 拒绝把一个目录当成落点：`rename` 盖不到目录上，而私钥那时可能已经落盘。
pub(super) fn refuse_directory(path: &Path, what: &'static str) -> Result<(), CeremonyError> {
    match fs::metadata(path) {
        Ok(meta) if meta.is_dir() => Err(CeremonyError::DestinationDirectory {
            what,
            path: path.display().to_string(),
        }),
        _ => Ok(()),
    }
}

/// 拒绝一份只读的既有落点。
///
/// `rename` 需要的是父目录的写权限，不是目标文件自己的：一份 `0444` 的既有构件会被安静地换掉。仪式
/// 要的是「我按你的意思写」，不是「我绕过了文件自己的保护」，所以这里显式拒绝。
pub(super) fn refuse_readonly(path: &Path, what: &'static str) -> Result<(), CeremonyError> {
    match fs::metadata(path) {
        Ok(meta) if meta.is_file() && meta.permissions().readonly() => {
            Err(CeremonyError::ReadOnly {
                what,
                path: path.display().to_string(),
            })
        }
        _ => Ok(()),
    }
}

/// 建出两份输出的父目录，让 [`same_destination`] 能拿到规范路径。
pub(super) fn prepare_parents(public: &Path, secret: &Path) -> Result<(), CeremonyError> {
    for path in [public, secret] {
        let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        else {
            continue;
        };
        fs::create_dir_all(parent).map_err(|source| CeremonyError::Io {
            what: "the output directory",
            path: parent.display().to_string(),
            source,
        })?;
    }
    Ok(())
}

fn key(path: &Path) -> PathBuf {
    // 已经存在的路径按真身比：符号链接、硬链接的别名都在这里被抹平。
    if let Ok(real) = fs::canonicalize(path) {
        return real;
    }
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let parent = fs::canonicalize(parent).unwrap_or_else(|_| parent.to_path_buf());
    parent.join(path.file_name().unwrap_or_default())
}
