// SPDX-License-Identifier: GPL-3.0-or-later
//! 七把创世私钥的落盘：一份 TOML、权限 0600、只在仪式现场写一次。
//!
//! 四条硬规则：
//!
//! - **不覆盖**：已存在的文件只有在调用方显式要求时才替换，且替换是**原子的**——先在同目录写一份新的
//!   0600 文件、落盘之后再 `rename` 过去。旧写法（先 `truncate` 再事后 `chmod`）有一个窗口：对端文件
//!   本来是组可读的，而那几秒里七把种子已经写进去了。
//! - **没有窗口**：不需要覆盖时用 `create_new`，检查与创建是同一个系统调用，两个并发的仪式不可能都
//!   通过。
//! - **权限 0600 从创建那一刻起**：`create_new` + `mode(0o600)` 是同一次 open 的属性，不是事后再设。
//! - **文件只在这里出现**：节点运行期没有任何代码路径读它——bootstrap 版本的校验只用公钥。

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use super::CeremonyError;
use crate::hex;

/// 私钥文件的一句话告警。命令行把它原样打给运行仪式的人。
pub const SECRET_WARNING: &str = "this file is the network's root of trust: keep it offline, never copy it onto a node, and never commit it";

/// 私钥文件的格式版本。
const SCHEMA_VERSION: u32 = 1;

/// 私钥文件里那行 `note`，与文件同生共死：拿到文件的人先读到它。
const NOTE: &str = "the seven genesis private keys. No node reads this file at runtime: a node boots from the public artifact alone. Losing four or more of these keys freezes the bootstrap list at its current version; regenerating while at least four are alive is the only safe response to partial loss.";

/// 使用者可读写的权限位。
///
/// 只在 Unix 上有意义：Windows 的文件权限是 ACL，`OpenOptions::mode` 不起作用，仪式在那边的私钥
/// 文件拿的是父目录继承下来的 ACL，不是 0600。这与 `keystore/file.rs` 里记的是同一条欠账。
#[cfg(unix)]
const SECRET_MODE: u32 = 0o600;

/// 私钥文件已存在且没有 `force` 时拒绝。调用方在写任何东西之前调用它，好让错误在人来得及反应的地方
/// 出现；真正的互斥由 [`write`] 里的 `create_new` 保证。
pub(super) fn guard(path: &Path, force: bool) -> Result<(), CeremonyError> {
    if path.exists() && !force {
        return Err(CeremonyError::SecretExists {
            path: path.display().to_string(),
        });
    }
    Ok(())
}

/// 取一段操作系统随机数，作为一把创世私钥的种子。
pub(super) fn random_seed() -> Result<[u8; 32], CeremonyError> {
    let mut seed = [0_u8; 32];
    getrandom::fill(&mut seed).map_err(|_| CeremonyError::Randomness)?;
    Ok(seed)
}

/// 写私钥文件：0600、默认拒绝覆盖、写完立刻落盘。
///
/// `force` 时先写同目录的临时文件再原子替换：目标路径上永远不存在一份「权限还没收紧、内容已经是种子」
/// 的文件。
pub(super) fn write(
    path: &Path,
    seeds: &[[u8; 32]],
    public_keys: &[String],
    issued_at: u64,
    force: bool,
) -> Result<(), CeremonyError> {
    let text = render(seeds, public_keys, issued_at);
    let target = if force {
        temporary(path)
    } else {
        path.to_path_buf()
    };
    write_new(&target, &text)?;
    if !force {
        return Ok(());
    }
    if let Err(source) = fs::rename(&target, path) {
        let _ = fs::remove_file(&target);
        return Err(io(path, source));
    }
    Ok(())
}

fn write_new(path: &Path, text: &str) -> Result<(), CeremonyError> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(SECRET_MODE);
    }
    let mut file = options.open(path).map_err(|source| io(path, source))?;
    file.write_all(text.as_bytes())
        .map_err(|source| io(path, source))?;
    file.sync_all().map_err(|source| io(path, source))?;
    Ok(())
}

/// 同目录下的一次性临时路径：进程号让它与别的仪式撞不上，`create_new` 让撞上时直接失败而不是覆盖。
fn temporary(path: &Path) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!(".{name}.{}.tmp", std::process::id()))
}

fn render(seeds: &[[u8; 32]], public_keys: &[String], issued_at: u64) -> String {
    let seeds = seeds
        .iter()
        .map(|seed| format!("\"{}\"", hex::encode(seed)))
        .collect::<Vec<_>>()
        .join(", ");
    let keys = public_keys
        .iter()
        .map(|key| format!("\"{key}\""))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "schema_version = {SCHEMA_VERSION}\n\
artifact = \"{}\"\n\
note = \"{NOTE}\"\n\
issued_at = {issued_at}\n\
seeds = [{seeds}]\n\
public_keys = [{keys}]\n",
        super::public::ARTIFACT_LABEL
    )
}

fn io(path: &Path, source: std::io::Error) -> CeremonyError {
    CeremonyError::Io {
        what: "the genesis secret file",
        path: path.display().to_string(),
        source,
    }
}
