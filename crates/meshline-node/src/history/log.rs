//! 一个会话的日志文件：追加写、读回、以及有界重写。
//!
//! 追加写是常态：一条记录一组帧，写完 fsync。崩溃留下的半截尾部在下次打开时被截掉——半条记录
//! 从来没有被当成一条记录，也就不存在「读到一半的状态」。
//!
//! 整份重写（有界淘汰时用）走存储 crate 同一条原子发布路径：同目录临时名 → fsync → rename →
//! fsync 目录。重写期间掉电，盘上要么是旧日志，要么是新日志，不会是半个文件。

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use super::record::Record;
use crate::error::NodeError;

/// 帧头的宽度：一段记录的长度，大端。
const HEADER: usize = 4;

/// 单条记录的字节上界。读取方据此拒绝「长度字段说有一吉字节」这种损坏。
const MAX_RECORD_BYTES: usize = 4 * 1024 * 1024;

/// 临时名的进程内序号，避免两次重写撞上同一个名字。
static TEMP_SERIAL: AtomicU64 = AtomicU64::new(0);

/// 读一份日志。文件不存在就是空日志。
///
/// 尾部有半条记录时把它截掉，并把这件事报给调用方：返回值里的 `recovered` 说明截掉了多少字节。
///
/// # Errors
///
/// 文件存在但读不出来、或中间那条记录损坏时返回错误。**中间的损坏不截断**：那不是崩溃留下的
/// 尾部，而是盘上的数据真的坏了，静默丢一半历史比报错更糟。
pub(super) fn load(path: &Path) -> Result<(Vec<Record>, usize), NodeError> {
    let mut bytes = Vec::new();
    match File::open(path) {
        Ok(mut file) => {
            file.read_to_end(&mut bytes)
                .map_err(|source| io_error("reading a history log", source))?;
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok((Vec::new(), 0)),
        Err(source) => return Err(io_error("opening a history log", source)),
    }
    let mut records = Vec::new();
    let mut cursor = 0_usize;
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
        let (record, used) = Record::decode(frame)?;
        if used != len {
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
pub(super) fn append(path: &Path, record: &Record) -> Result<(), NodeError> {
    let payload = record.encode()?;
    let len = u32::try_from(payload.len()).map_err(|_| NodeError::Malformed {
        what: "a history record does not fit in one frame",
    })?;
    let mut frame = Vec::with_capacity(HEADER + payload.len());
    frame.extend_from_slice(&len.to_be_bytes());
    frame.extend_from_slice(&payload);
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|source| io_error("opening a history log for append", source))?;
    file.write_all(&frame)
        .and_then(|()| file.sync_data())
        .map_err(|source| io_error("appending to a history log", source))
}

/// 用给定的记录整体重写一份日志（原子发布）。
///
/// # Errors
///
/// 目录建不起来、临时文件写不进去、fsync 或 rename 失败时返回错误；目标位置保持原样。
pub(super) fn rewrite(path: &Path, records: &[Record]) -> Result<(), NodeError> {
    let dir = path.parent().filter(|dir| !dir.as_os_str().is_empty());
    if let Some(dir) = dir {
        fs::create_dir_all(dir)
            .map_err(|source| io_error("creating a history directory", source))?;
    }
    let mut bytes = Vec::new();
    for record in records {
        let payload = record.encode()?;
        let len = u32::try_from(payload.len()).map_err(|_| NodeError::Malformed {
            what: "a history record does not fit in one frame",
        })?;
        bytes.extend_from_slice(&len.to_be_bytes());
        bytes.extend_from_slice(&payload);
    }
    let dir = dir.unwrap_or(Path::new("."));
    let serial = TEMP_SERIAL.fetch_add(1, Ordering::Relaxed);
    let temp = dir.join(format!(".{}.{serial}.history.tmp", std::process::id()));
    let published = write_and_sync(&temp, &bytes).and_then(|()| fs::rename(&temp, path));
    match published {
        Ok(()) => sync_dir(dir),
        Err(source) => {
            let _ = fs::remove_file(&temp);
            Err(io_error("rewriting a history log", source))
        }
    }
}

fn truncate(path: &Path, len: usize) -> Result<(), NodeError> {
    let file = OpenOptions::new()
        .write(true)
        .open(path)
        .map_err(|source| io_error("opening a history log to drop a torn tail", source))?;
    file.set_len(len as u64)
        .and_then(|()| file.sync_all())
        .map_err(|source| io_error("dropping a torn tail from a history log", source))
}

fn write_and_sync(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

fn sync_dir(dir: &Path) -> Result<(), NodeError> {
    File::open(dir)
        .and_then(|handle| handle.sync_all())
        .map_err(|source| io_error("syncing a history directory", source))
}

fn io_error(what: &'static str, source: io::Error) -> NodeError {
    NodeError::Io { what, source }
}

#[cfg(test)]
mod tests {
    use super::*;
    use meshline_core::{IdentityId, MessageId};
    use meshline_message::MessageState;

    fn record(seq: u64, body: &[u8]) -> Record {
        Record::Message {
            seq,
            id: MessageId::from_bytes([1; 32]),
            direction: super::super::record::Direction::Outbound,
            sender: IdentityId::from_bytes([2; 32]),
            sent_at_ms: 5,
            state: MessageState::LocalPendingChain,
            body: body.to_vec(),
        }
    }

    fn temp(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("meshline-history-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn appended_records_survive_reopening_and_a_torn_tail_is_dropped() {
        let dir = temp("torn");
        let path = dir.join("log");
        append(&path, &record(1, b"first")).expect("append");
        append(&path, &record(2, b"second")).expect("append");
        // 模拟崩溃：尾部多出半条记录。
        let mut handle = OpenOptions::new().append(true).open(&path).expect("open");
        handle.write_all(&[0, 0, 0, 9, b'x']).expect("torn tail");
        drop(handle);

        let (records, torn) = load(&path).expect("load");
        assert_eq!(records.len(), 2);
        assert_eq!(torn, 5);
        // 尾巴已经被截掉：再读一次是干净的。
        let (again, torn) = load(&path).expect("reload");
        assert_eq!(again.len(), 2);
        assert_eq!(torn, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rewriting_publishes_the_new_set_atomically() {
        let dir = temp("rewrite");
        let path = dir.join("log");
        append(&path, &record(1, b"a")).expect("append");
        append(&path, &record(2, b"b")).expect("append");
        rewrite(&path, &[record(2, b"b")]).expect("rewrite");
        let (records, torn) = load(&path).expect("load");
        assert_eq!(records, vec![record(2, b"b")]);
        assert_eq!(torn, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
