// SPDX-License-Identifier: GPL-3.0-or-later
//! 明文状态到密文的迁移：一次一个文件，原子替换。
//!
//! 升级之后第一次启动，盘上躺着的是旧版本的明文（历史日志、群文件、频道记录、联系人簿、密钥文件）。
//! 这里把它们逐份封盘：读明文 → 封进临时文件 → fsync → rename → fsync 目录。rename 之后原来的
//! 明文路径上就已经是密文，中间不存在「两份都在」或「两份都没有」的时刻。
//!
//! 失败即停：第一份出错就返回错误，节点不起。已经换好的文件照旧能读（它们用的是同一把钥匙），
//! 出错的那份仍然是原样的明文——所以一次失败的迁移既不会丢数据，也不会留下半份文件。
//!
//! 幂等：已经封过的文件（以魔数开头）直接跳过，第二次运行迁移 0 份。

use std::path::{Path, PathBuf};

use super::error::VaultError;
use super::file;
use super::format;
use super::state_key::StateKey;

/// 目录 → 里面由**这一层**整份封盘的文件扩展名。
///
/// `history/*.log` 刻意不在这里：日志是「一条记录一份密文」的追加式布局，整份封盘会让
/// `history::log::load` 把 nonce 当成帧长来读。日志由它自己的迁移路径处理（`History::open` 里，
/// 同一套封盘、同一条发布路径）。两层共用一个文件头，所以「封过没有」仍然一眼可判。
pub(crate) const SEALED_DIRS: [(&str, &str); 2] = [("groups", "group"), ("channels", "channel")];

/// 目录 → 里面可能已经有封过盘的文件（历史也在里面：它的布局由 `history` 负责）。
pub(crate) const SCANNED_DIRS: [(&str, &str); 3] = [
    ("history", "log"),
    ("groups", "group"),
    ("channels", "channel"),
];

/// 要迁移哪些东西。路径都由调用方按配置给出，这里不认识配置。
pub(crate) struct Plan {
    /// 身份密钥文件。
    pub(crate) keystore: PathBuf,
    /// 联系人簿；没配置路径时是 `None`。
    pub(crate) contacts: Option<PathBuf>,
    /// 数据目录本身（历史、群、频道都在它下面）。
    pub(crate) data_dir: PathBuf,
}

/// 跑一次迁移，返回这一次封盘了多少份文件。
///
/// # Errors
///
/// 读不成、封不成或发布不成时返回错误；出错的那一份保持原样。
pub(crate) fn migrate(key: &StateKey, plan: &Plan) -> Result<usize, VaultError> {
    let mut sealed = 0_usize;
    sealed += usize::from(seal_one(key, &plan.keystore)?);
    if let Some(contacts) = plan.contacts.as_deref() {
        sealed += usize::from(seal_one(key, contacts)?);
    }
    for (subdir, extension) in SEALED_DIRS {
        for path in files_in(&plan.data_dir.join(subdir), extension)? {
            sealed += usize::from(seal_one(key, &path)?);
        }
    }
    Ok(sealed)
}

/// 这份 `data_dir` 里是否已经有封过盘的状态文件。
///
/// 只在「没有 `vault.toml`」时问一次：有密文却没有元数据，说明元数据丢了，此时生成一把新钥匙
/// 只会把已有文件永久锁死。外壳也问这一句（[`crate::vault::has_sealed_state`]）来区分第一次启动
/// 与元数据丢失——前者该让人设口令，后者不该。
///
/// # Errors
///
/// 目录或其下的状态目录读不出来时返回错误。
pub fn has_sealed_state(dir: &Path) -> Result<bool, VaultError> {
    for entry in read_dir(dir)? {
        if format::is_sealed(&head(&entry)?) {
            return Ok(true);
        }
    }
    for (subdir, extension) in SCANNED_DIRS {
        for path in files_in(&dir.join(subdir), extension)? {
            if format::is_sealed(&head(&path)?) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn seal_one(key: &StateKey, path: &Path) -> Result<bool, VaultError> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(source) => {
            return Err(VaultError::Io {
                what: "reading a plaintext state file to seal it",
                source,
            });
        }
    };
    if format::is_sealed(&bytes) {
        return Ok(false);
    }
    file::publish(key, path, &bytes)?;
    Ok(true)
}

fn files_in(dir: &Path, extension: &str) -> Result<Vec<PathBuf>, VaultError> {
    let mut paths: Vec<PathBuf> = read_dir(dir)?
        .into_iter()
        .filter(|path| path.extension().is_some_and(|found| found == extension))
        .collect();
    paths.sort();
    Ok(paths)
}

fn read_dir(dir: &Path) -> Result<Vec<PathBuf>, VaultError> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => {
            return Err(VaultError::Io {
                what: "listing a state directory",
                source,
            });
        }
    };
    let mut paths = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            paths.push(path);
        }
    }
    Ok(paths)
}

fn head(path: &Path) -> Result<Vec<u8>, VaultError> {
    use std::io::Read;
    let mut bytes = vec![0_u8; format::STREAM_HEADER.len()];
    match std::fs::File::open(path) {
        Ok(mut file) => {
            let read = file.read(&mut bytes).unwrap_or_default();
            bytes.truncate(read);
            Ok(bytes)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(source) => Err(VaultError::Io {
            what: "reading the head of a state file",
            source,
        }),
    }
}
