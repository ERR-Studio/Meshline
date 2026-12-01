// SPDX-License-Identifier: GPL-3.0-or-later
//! 追加式日志的封盘帧：固定文件头、一条记录一份密文、明文日志的一次性迁移。
//!
//! 文件布局：头部 `[MSHLVLT1][VERSION]`，之后是日志自己的 `[u32 长度][nonce 24][密文+tag]` 帧。
//! 头部让「这份日志封过没有」一眼可判，迁移因此是幂等的。
//!
//! **一份日志只能由这里封，不能由 [`crate::vault`] 的整份封盘碰。** 整份封盘把头之后的全部字节当成
//! 一段密文，而这里把同一段字节当成一帧一帧的 `[u32 长度][nonce][密文]`。两种布局共用同一个魔数，
//! 所以「封错了格式」不会在写入时报错：读的时候把 nonce 当帧长解，运气好报 malformed，运气不好
//! 把整份历史当成一条半截尾巴截掉。这不是假设——这一层第一次接线时就是这样，评审把它抓了出来。
//! 规矩因此写成两条：`vault::migrate::SEALED_DIRS` 里不得出现日志的扩展名；日志的封盘与迁移都只在
//! 本模块（以及调用它的 `History::open`）里发生。

use std::path::Path;

use crate::error::NodeError;
use crate::vault::{self, StateKey};

/// 日志文件的固定头部。
pub(super) const HEADER: [u8; vault::STREAM_HEADER.len()] = vault::STREAM_HEADER;

/// 头部宽度。
pub(crate) const HEADER_LEN: usize = HEADER.len();

/// 封一条记录的载荷。
pub(super) fn seal(key: &StateKey, path: &Path, payload: &[u8]) -> Result<Vec<u8>, NodeError> {
    let purpose = vault::purpose_of(path)?;
    Ok(key.seal_record(&purpose, payload)?)
}

/// 打开一帧的密文载荷。
pub(super) fn open(key: &StateKey, purpose: &str, frame: &[u8]) -> Result<Vec<u8>, NodeError> {
    Ok(key.open_record(purpose, frame)?)
}

/// 把一组载荷整份写成封盘日志（原子发布）。
pub(super) fn publish(key: &StateKey, path: &Path, payloads: &[Vec<u8>]) -> Result<(), NodeError> {
    super::ensure_dir(path)?;
    let purpose = vault::purpose_of(path)?;
    let mut bytes = Vec::with_capacity(HEADER_LEN + payloads.len() * 96);
    bytes.extend_from_slice(&HEADER);
    for payload in payloads {
        let sealed = key.seal_record(&purpose, payload)?;
        let len = u32::try_from(sealed.len()).map_err(|_| NodeError::Malformed {
            what: "a sealed history record does not fit in one frame",
        })?;
        bytes.extend_from_slice(&len.to_be_bytes());
        bytes.extend_from_slice(&sealed);
    }
    let dir = super::dir_of(path);
    let temp = dir.join(format!(
        ".{}.{}.history.tmp",
        std::process::id(),
        super::next_temp_serial()
    ));
    let published = write_and_sync(&temp, &bytes).and_then(|()| std::fs::rename(&temp, path));
    match published {
        Ok(()) => super::sync_dir(&dir),
        Err(source) => {
            let _ = std::fs::remove_file(&temp);
            Err(NodeError::Io {
                what: "rewriting a history log",
                source,
            })
        }
    }
}

/// 把一份明文日志就地封盘。已经封过的返回 `false`。
///
/// 明文帧按日志自己的 4 字节长度切开，逐条重新封盘；尾部那半条按读取路径的语义丢弃（它从来没被
/// 当成一条记录）。
pub(crate) fn migrate(key: &StateKey, path: &Path) -> Result<bool, NodeError> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(source) => {
            return Err(NodeError::Io {
                what: "reading a plaintext history log to seal it",
                source,
            });
        }
    };
    if vault::is_sealed_bytes(&bytes) {
        return Ok(false);
    }
    let mut payloads = Vec::new();
    let mut cursor = 0_usize;
    while cursor + super::HEADER <= bytes.len() {
        let header = &bytes[cursor..cursor + super::HEADER];
        let len = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
        if len > super::MAX_RECORD_BYTES {
            return Err(NodeError::Malformed {
                what: "a plaintext history record declares a length wider than any record can be",
            });
        }
        let start = cursor + super::HEADER;
        let Some(frame) = bytes.get(start..start + len) else {
            break;
        };
        payloads.push(frame.to_vec());
        cursor = start + len;
    }
    publish(key, path, &payloads)?;
    Ok(true)
}

fn write_and_sync(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut file = std::fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}
