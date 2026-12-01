// SPDX-License-Identifier: GPL-3.0-or-later
//! 整份状态文件的原子读写：临时名 → fsync → rename → fsync 目录。
//!
//! 群状态与频道记录都是「一份小文件说清一件事」。两份都用这条发布路径，所以掉电只留旧文件或新
//! 文件，不会有半个。临时名带一个进程内序号：同一进程里两条不同的保存不会撞上同一个临时名。

use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::error::NodeError;

/// 进程内的临时名序号。
static TEMP_SERIAL: AtomicU64 = AtomicU64::new(0);

/// 把 `bytes` 发布到 `path`。
///
/// # Errors
///
/// 目录建不起来、临时文件写不进去、fsync 或 rename 失败时返回错误。
pub(crate) fn publish(path: &Path, bytes: &[u8]) -> Result<(), NodeError> {
    let dir = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(dir).map_err(|source| NodeError::Io {
        what: "creating a state directory",
        source,
    })?;
    let serial = TEMP_SERIAL.fetch_add(1, Ordering::Relaxed);
    let temp = dir.join(format!(".{}.{serial}.state.tmp", std::process::id()));
    let published = std::fs::File::create(&temp)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(&temp, path));
    match published {
        Ok(()) => {
            // 目录项也要落盘，否则掉电之后文件在、目录里没有它。这一步失败就是失败：调用方据此
            // 知道「记下了」还站不住。
            std::fs::File::open(dir)
                .and_then(|handle| handle.sync_all())
                .map_err(|source| NodeError::Io {
                    what: "syncing a state directory",
                    source,
                })
        }
        Err(source) => {
            let _ = std::fs::remove_file(&temp);
            Err(NodeError::Io {
                what: "publishing a state file",
                source,
            })
        }
    }
}

/// 读一份状态文件。文件不存在就是 `None`。
///
/// # Errors
///
/// 文件存在但读不出来时返回错误。
pub(crate) fn read(path: &Path) -> Result<Option<Vec<u8>>, NodeError> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(NodeError::Io {
            what: "reading a state file",
            source,
        }),
    }
}
