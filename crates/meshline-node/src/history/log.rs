// SPDX-License-Identifier: GPL-3.0-or-later
//! 一个会话的日志文件：追加写、读回、以及有界重写。
//!
//! 追加写是常态：一条记录一组帧，写完 fsync。崩溃留下的半截尾部在下次打开时被截掉——半条记录
//! 从来没有被当成一条记录，也就不存在「读到一半的状态」。
//!
//! 盘上那份是密文：文件头之后，每一条记录各自带一个随机 nonce 封盘（见 [`sealed`]）。**一条记录
//! 一份 nonce，不是整份文件一个**——整份封盘会让每条新消息都要重写整份日志，把「追加然后 fsync」
//! 换成 O(n) 的重写。这里保留追加写，耐久语义与加密前完全一致。
//!
//! 整份重写（有界淘汰时用）走原子发布路径：同目录临时名 → fsync → rename → fsync 目录。重写期间
//! 掉电，盘上要么是旧日志，要么是新日志，不会是半个文件。

mod disk;
mod sealed;

pub(crate) use disk::{dir_of, ensure_dir, io_error, next_temp_serial, sync_dir};

use disk::truncate;

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::Mutex;

use super::record::Record;
use crate::error::NodeError;
use crate::vault::StateKey;

pub(super) use sealed::HEADER_LEN;
pub(crate) use sealed::migrate;

/// 帧头的宽度：一段记录的长度，大端。
const HEADER: usize = 4;

/// 单条记录的字节上界。读取方据此拒绝「长度字段说有一吉字节」这种损坏。
pub(super) const MAX_RECORD_BYTES: usize = 4 * 1024 * 1024;

/// 本进程已经建好、并且目录项已经落盘的日志文件。
///
/// 只在内存里：进程重启之后每个文件都要重新确认一次目录项，这正是想要的——重启前的 fsync 结果是
/// 上一次进程知道的事。
static CREATED: Mutex<Vec<std::path::PathBuf>> = Mutex::new(Vec::new());

/// 这个文件是不是本进程建好并且落过目录项的。
fn created(path: &Path) -> bool {
    CREATED
        .lock()
        .is_ok_and(|created| created.iter().any(|known| known == path))
}

/// 记下「这个文件的目录项已经落盘」。
fn remember_created(path: &Path) {
    if let Ok(mut created) = CREATED.lock() {
        if !created.iter().any(|known| known == path) {
            created.push(path.to_path_buf());
        }
    }
}

/// 读一份日志。文件不存在就是空日志。
///
/// 尾部有半条记录时把它截掉，并把这件事报给调用方：返回值里的 `recovered` 说明截掉了多少字节。
///
/// # Errors
///
/// 文件存在但读不出来、不是封盘布局、或中间那条记录损坏时返回错误。**中间的损坏不截断**：那不是
/// 崩溃留下的尾部，而是盘上的数据真的坏了，静默丢一半历史比报错更糟。
pub(super) fn load(key: &StateKey, path: &Path) -> Result<(Vec<Record>, usize), NodeError> {
    let mut bytes = Vec::new();
    match File::open(path) {
        Ok(mut file) => {
            file.read_to_end(&mut bytes)
                .map_err(|source| io_error("reading a history log", source))?;
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok((Vec::new(), 0)),
        Err(source) => return Err(io_error("opening a history log", source)),
    }
    let purpose = crate::vault::purpose_of(path)?;
    if !crate::vault::is_sealed_bytes(&bytes) {
        return Err(NodeError::Malformed {
            what: "a history log is not sealed; the vault migration has not run over this data_dir",
        });
    }
    let mut records = Vec::new();
    let mut cursor = HEADER_LEN;
    while cursor < bytes.len() {
        let Some(header) = bytes.get(cursor..cursor + HEADER) else {
            break;
        };
        let len = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
        if len > MAX_RECORD_BYTES {
            return Err(NodeError::Malformed {
                what: "a history record declares a length wider than any record can be",
            });
        }
        let start = cursor + HEADER;
        let Some(frame) = bytes.get(start..start + len) else {
            break;
        };
        let plain = sealed::open(key, &purpose, frame)?;
        let (record, used) = Record::decode(&plain)?;
        if used != plain.len() {
            return Err(NodeError::Malformed {
                what: "a history record does not fill the frame it was written in",
            });
        }
        records.push(record);
        cursor = start + len;
    }
    let torn = bytes.len() - cursor;
    if torn > 0 {
        truncate(path, cursor)?;
    }
    Ok((records, torn))
}

/// 追加一条记录并 fsync。返回之后，这条记录在重启之后还在。
///
/// # Errors
///
/// 目录不可写、写不进去或 fsync 失败时返回错误；此时文件里可能多出一条（或不完整的）记录，
/// 下一次打开会按帧边界读回，半条尾巴被截掉。
pub(super) fn append(key: &StateKey, path: &Path, record: &Record) -> Result<(), NodeError> {
    let payload = sealed::seal(key, path, &record.encode()?)?;
    let len = u32::try_from(payload.len()).map_err(|_| NodeError::Malformed {
        what: "a history record does not fit in one frame",
    })?;
    let mut frame = Vec::with_capacity(HEADER + payload.len());
    frame.extend_from_slice(&len.to_be_bytes());
    frame.extend_from_slice(&payload);
    // 新建出来的文件多一步：目录项本身也要 fsync，否则掉电之后文件存在但目录里没有它。
    // 「新」按本进程见过没见过来算，不按 `exists()`：上一次追加可能已经建了文件但目录 fsync 失败，
    // 那一次没报成功——重试时文件已经在了，可它的目录项还没落盘，`exists()` 会让这一步被跳过。
    let fresh = !created(path);
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|source| io_error("opening a history log for append", source))?;
    let empty = file
        .metadata()
        .map_err(|source| io_error("measuring a history log", source))?
        .len()
        == 0;
    if empty {
        frame.splice(0..0, sealed::HEADER);
    }
    file.write_all(&frame)
        .and_then(|()| file.sync_data())
        .map_err(|source| io_error("appending to a history log", source))?;
    if fresh {
        let dir = dir_of(path);
        // 目录项没落盘，就等于这条记录随时可能整个消失：fsync 失败要报上去，调用方据此不回确认，
        // 发送方重发。文件里可能已经多了一条，重读按帧边界处理，不会读错。
        sync_dir(&dir)?;
        remember_created(path);
    }
    Ok(())
}

/// 用给定的记录整体重写一份日志（原子发布）。
///
/// # Errors
///
/// 目录建不起来、临时文件写不进去、fsync 或 rename 失败时返回错误；目标位置保持原样。
pub(super) fn rewrite(key: &StateKey, path: &Path, records: &[Record]) -> Result<(), NodeError> {
    let mut payloads = Vec::with_capacity(records.len());
    for record in records {
        payloads.push(record.encode()?);
    }
    sealed::publish(key, path, &payloads)
}

#[cfg(test)]
mod tests;
