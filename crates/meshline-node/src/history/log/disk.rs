// SPDX-License-Identifier: GPL-3.0-or-later
//! 日志文件的读写辅助：原子发布用的临时名、目录 fsync、丢掉半截尾部。
//!
//! 这些都是「让盘上的状态真的落下去」的那一半，和封盘格式无关，所以单独放一处。

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::error::NodeError;

/// 临时名的进程内序号，避免两次重写撞上同一个名字。
static TEMP_SERIAL: AtomicU64 = AtomicU64::new(0);

/// 丢掉文件尾部的半条记录（崩溃留下的那半条从来不算记录）。
pub(crate) fn truncate(path: &Path, len: usize) -> Result<(), NodeError> {
    let file = OpenOptions::new()
        .write(true)
        .open(path)
        .map_err(|source| io_error("opening a history log to drop a torn tail", source))?;
    file.set_len(len as u64)
        .and_then(|()| file.sync_all())
        .map_err(|source| io_error("dropping a torn tail from a history log", source))
}

/// 目录项也要落盘，否则掉电之后文件在、目录里没有它。
///
/// Windows 上 `File::open` 打不开目录，那一步在那里直接跳过（与本 crate 其它落盘路径同一条欠账）。
#[cfg(unix)]
pub(crate) fn sync_dir(dir: &Path) -> Result<(), NodeError> {
    File::open(dir)
        .and_then(|handle| handle.sync_all())
        .map_err(|source| io_error("syncing a history directory", source))
}

#[cfg(not(unix))]
pub(crate) fn sync_dir(_dir: &Path) -> Result<(), NodeError> {
    Ok(())
}

/// 一次有界重写的临时名序号（`sealed` 里的发布路径用）。
pub(crate) fn next_temp_serial() -> u64 {
    TEMP_SERIAL.fetch_add(1, Ordering::Relaxed)
}

/// 目录建好（不存在就建）。
pub(crate) fn ensure_dir(path: &Path) -> Result<(), NodeError> {
    let dir = dir_of(path);
    fs::create_dir_all(&dir).map_err(|source| io_error("creating a history directory", source))
}

/// 文件所在目录；没有父目录时是当前目录。
pub(crate) fn dir_of(path: &Path) -> std::path::PathBuf {
    path.parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .map_or_else(|| std::path::PathBuf::from("."), Path::to_path_buf)
}

/// 一条读写成败的错误。
pub(crate) fn io_error(what: &'static str, source: io::Error) -> NodeError {
    NodeError::Io { what, source }
}
