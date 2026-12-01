// SPDX-License-Identifier: GPL-3.0-or-later
//! 封盘文件的原子发布与读取。
//!
//! 发布路径与群状态、频道记录原来那条完全一致：临时名 → fsync → rename → fsync 目录。区别只有
//! 两点：写进临时文件的是密文，临时文件从创建那一刻就是 `0600`。掉电之后盘上要么是旧密文，要么
//! 是新密文；明文从头到尾只出现在内存里。
//!
//! 一次加密写入没有 fsync，就等于没有落盘——这条语义不因为加了加密而放宽。

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::error::VaultError;
use super::state_key::StateKey;

/// 进程内的临时名序号。
static TEMP_SERIAL: AtomicU64 = AtomicU64::new(0);

/// 读一份封盘文件，返回明文。文件不存在就是 `None`。
pub(super) fn read(key: &StateKey, path: &Path) -> Result<Option<Vec<u8>>, VaultError> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(VaultError::Io {
                what: "reading a sealed state file",
                source,
            });
        }
    };
    let purpose = super::purpose_of(path)?;
    key.open_file(&purpose, &bytes).map(Some)
}

/// 把一份明文封起来并原子发布到 `path`。
pub(super) fn publish(key: &StateKey, path: &Path, plaintext: &[u8]) -> Result<(), VaultError> {
    let purpose = super::purpose_of(path)?;
    let sealed = key.seal_file(&purpose, plaintext)?;
    publish_raw(path, &sealed)
}

/// 封盘并新建一份状态文件：目标已存在就失败，且新文件的内容要么全在、要么不在。
///
/// 走临时文件 + `hard_link`：链接是原子的，目标已存在时内核直接拒绝，所以两个并发的初始化不会各写
/// 一份身份；内容先进临时文件并 fsync，所以半份状态文件不会顶着正式名字留在盘上。
pub(super) fn publish_new(key: &StateKey, path: &Path, plaintext: &[u8]) -> Result<(), VaultError> {
    let purpose = super::purpose_of(path)?;
    let sealed = key.seal_file(&purpose, plaintext)?;
    let dir = parent_of(path);
    std::fs::create_dir_all(&dir).map_err(|source| VaultError::Io {
        what: "creating a state directory",
        source,
    })?;
    let serial = TEMP_SERIAL.fetch_add(1, Ordering::Relaxed);
    let temp = dir.join(format!(".{}.{serial}.vault.new", std::process::id()));
    if let Err(source) = write_private(&temp, &sealed) {
        let _ = std::fs::remove_file(&temp);
        return Err(VaultError::Io {
            what: "writing a new sealed state file",
            source,
        });
    }
    let installed = std::fs::hard_link(&temp, path);
    // 链接装好之后临时名就没用了；删不掉只留下一个 0600 的密文临时文件，不影响状态。
    let _ = std::fs::remove_file(&temp);
    match installed {
        Ok(()) => sync_dir(&dir),
        // exFAT / FAT / 部分 FUSE 与网络挂载没有硬链接。那里退回「独占创建再写」：不覆盖的保证仍在
        // （`create_new` 由内核判定）。写失败时把半份文件删掉、写成功后照样 fsync 目录，所以这一条
        // 与临时文件那条给出同一个结果：要么完整的一份，要么没有。差别只在掉电瞬间——见
        // `docs/at-rest-encryption.md`。
        Err(source)
            if matches!(
                source.kind(),
                std::io::ErrorKind::Unsupported | std::io::ErrorKind::PermissionDenied
            ) =>
        {
            install_exclusive(path, &sealed)?;
            sync_dir(&dir)
        }
        Err(source) => Err(VaultError::Io {
            what: "installing a new sealed state file",
            source,
        }),
    }
}

fn install_exclusive(path: &Path, sealed: &[u8]) -> Result<(), VaultError> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    set_private(&mut options);
    let mut handle = options.open(path).map_err(|source| VaultError::Io {
        what: "creating a new sealed state file",
        source,
    })?;
    if let Err(source) = handle.write_all(sealed).and_then(|()| handle.sync_all()) {
        // 半份文件顶着正式名字比「没有文件」更糟：重试会被 `create_new` 拒掉，读又读不出来。
        drop(handle);
        let _ = std::fs::remove_file(path);
        return Err(VaultError::Io {
            what: "writing a new sealed state file",
            source,
        });
    }
    Ok(())
}

/// 原子发布一段字节（已经是要写的内容）。`vault.toml` 用它，因为那份文件本身不加密。
pub(super) fn publish_raw(path: &Path, bytes: &[u8]) -> Result<(), VaultError> {
    let dir = parent_of(path);
    std::fs::create_dir_all(&dir).map_err(|source| VaultError::Io {
        what: "creating a state directory",
        source,
    })?;
    let serial = TEMP_SERIAL.fetch_add(1, Ordering::Relaxed);
    let temp = dir.join(format!(".{}.{serial}.vault.tmp", std::process::id()));
    let published = write_private(&temp, bytes).and_then(|()| std::fs::rename(&temp, path));
    match published {
        Ok(()) => sync_dir(&dir),
        Err(source) => {
            let _ = std::fs::remove_file(&temp);
            Err(VaultError::Io {
                what: "publishing a sealed state file",
                source,
            })
        }
    }
}

fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    set_private(&mut options);
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// 目录项也要落盘，否则掉电之后文件在、目录里没有它。
///
/// Windows 上 `File::open` 打不开目录（要 `FILE_FLAG_BACKUP_SEMANTICS`），所以那一步在那里直接跳过，
/// 与本 crate 其它落盘路径的欠账一致：Windows 的「目录项耐久」还没有实现。
#[cfg(unix)]
fn sync_dir(dir: &Path) -> Result<(), VaultError> {
    std::fs::File::open(dir)
        .and_then(|handle| handle.sync_all())
        .map_err(|source| VaultError::Io {
            what: "syncing a state directory",
            source,
        })
}

#[cfg(not(unix))]
fn sync_dir(_dir: &Path) -> Result<(), VaultError> {
    Ok(())
}

fn parent_of(path: &Path) -> PathBuf {
    path.parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

#[cfg(unix)]
fn set_private(options: &mut std::fs::OpenOptions) {
    use std::os::unix::fs::OpenOptionsExt;
    options.mode(0o600);
}

#[cfg(not(unix))]
fn set_private(_options: &mut std::fs::OpenOptions) {
    // Windows 没有 POSIX 权限位；ACL 收紧要平台绑定，尚未接入（与本 crate 原有的 0600 欠账同一处）。
}
