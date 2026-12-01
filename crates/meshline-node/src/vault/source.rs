// SPDX-License-Identifier: GPL-3.0-or-later
//! 口令从哪来：终端提示，还是调用方从文件描述符读来的一行。
//!
//! `meshline --passphrase-fd <n>` 走后者：凭据在一个 fd 上，既不进 argv（`/proc/<pid>/cmdline`），也
//! 不进环境变量（会被每个子进程继承，可从 `/proc/<pid>/environ` 读到）。systemd 的
//! `LoadCredentialEncrypted=` 给的是只读文件，unit 里用重定向把它接到 fd 上。
//! **没有** `--passphrase <value>`，也没有 `MESHLINE_PASSPHRASE`：它们方便到一定会有人用。
//!
//! 两条路走同一段 Argon2id 派生与同一个检查值核对，所以口令错了永远是同一个
//! [`VaultError::WrongPassphrase`]——界面不必按「口令是从哪来的」分情况。

use std::io::Read;
#[cfg(unix)]
use std::path::Path;

use super::error::VaultError;
use super::passphrase;

/// 一条口令最多这么多字节。systemd 凭据可以任意大，口令不该有这么大。
const MAX_BYTES: u64 = 4096;

/// 口令的来源。
#[derive(Clone, Copy)]
pub enum Source<'a> {
    /// 问终端（交互式启动）。
    Prompt,
    /// 调用方给的一串口令（`--passphrase-fd`、界面）。
    Supplied(&'a str),
}

impl Source<'_> {
    /// 一份已经设置过的口令。
    pub(super) fn existing(&self) -> Result<String, VaultError> {
        match self {
            Self::Prompt => passphrase::prompt_existing(),
            Self::Supplied(text) => Ok((*text).to_owned()),
        }
    }

    /// 一份新的口令：提示两遍，或者检查调用方给的那串的长度。
    pub(super) fn fresh(&self) -> Result<String, VaultError> {
        match self {
            Self::Prompt => passphrase::prompt_new(),
            Self::Supplied(text) => {
                if text.chars().count() >= passphrase::MIN_CHARS {
                    return Ok((*text).to_owned());
                }
                Err(reason(format!(
                    "the vault passphrase is shorter than {} characters",
                    passphrase::MIN_CHARS
                )))
            }
        }
    }
}

/// 从文件描述符 `fd` 读一行口令。
///
/// 本 crate 禁止 `unsafe`，所以按 fd 号重新打开一次：Linux 走 `/proc/self/fd/<n>`，其它 Unix 走
/// `/dev/fd/<n>`。管道与凭据文件都可以这样读，普通文件从头读。行尾的换行（`echo` 留下的）去掉。
///
/// # Errors
///
/// fd 号非法、没有打开、内容不是 UTF-8、或长于 [`MAX_BYTES`] 时返回错误。
pub fn read_fd(fd: i32) -> Result<String, VaultError> {
    if fd < 0 {
        return Err(reason(format!(
            "--passphrase-fd {fd} is not a file descriptor"
        )));
    }
    let path = fd_path(fd)?;
    let file = std::fs::File::open(&path).map_err(|error| {
        reason(format!(
            "cannot read file descriptor {fd} ({}): {error}",
            path.display()
        ))
    })?;
    let mut text = String::new();
    file.take(MAX_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|error| reason(format!("cannot read file descriptor {fd}: {error}")))?;
    if text.len() as u64 > MAX_BYTES {
        return Err(reason(format!(
            "the passphrase on file descriptor {fd} is longer than {MAX_BYTES} bytes"
        )));
    }
    Ok(text.trim_end_matches(['\n', '\r']).to_owned())
}

#[cfg(unix)]
fn fd_path(fd: i32) -> Result<std::path::PathBuf, VaultError> {
    #[cfg(target_os = "linux")]
    const ROOT: &str = "/proc/self/fd";
    #[cfg(not(target_os = "linux"))]
    const ROOT: &str = "/dev/fd";
    Ok(Path::new(ROOT).join(fd.to_string()))
}

#[cfg(not(unix))]
fn fd_path(_fd: i32) -> Result<std::path::PathBuf, VaultError> {
    Err(reason(
        "--passphrase-fd is a Unix file descriptor; this platform has none".to_owned(),
    ))
}

fn reason(text: String) -> VaultError {
    VaultError::PassphraseRequired { reason: text }
}
