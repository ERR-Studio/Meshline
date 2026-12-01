//! 七把创世私钥的落盘：一份 TOML、权限 0600、只在仪式现场写一次。
//!
//! 三条硬规则，与密钥文件（[`crate::keystore`]）同源：
//!
//! - 已存在的文件**不覆盖**，除非调用方显式要求：覆盖它就是销毁旧钥匙环，而旧钥匙环签过的每一版
//!   bootstrap 列表都还是网络正在用的。
//! - 权限 0600，写完再设一次：目标文件如果本来是组可读的，`truncate` 不会把权限改回来。
//! - 文件只在这里出现。节点运行期没有任何代码路径读它——bootstrap 版本的校验只用公钥。

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

use super::CeremonyError;
use crate::hex;

/// 私钥文件的一句话告警。命令行把它原样打给运行仪式的人。
pub const SECRET_WARNING: &str = "this file is the network's root of trust: keep it offline, never copy it onto a node, and never commit it";

/// 私钥文件的格式版本。
const SCHEMA_VERSION: u32 = 1;

/// 私钥文件里那行 `note`，与文件同生共死：拿到文件的人先读到它。
const NOTE: &str = "the seven genesis private keys. No node reads this file at runtime: a node boots from the public artifact alone. Losing four or more of these keys freezes the bootstrap list at its current version; regenerating while at least four are alive is the only safe response to partial loss.";

/// 使用者可读写的权限位。
const SECRET_MODE: u32 = 0o600;

/// 私钥文件已存在且没有 `force` 时拒绝。调用方在写任何东西之前调用它。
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

/// 写私钥文件：0600、拒绝覆盖、写完立刻落盘。
pub(super) fn write(
    path: &Path,
    seeds: &[[u8; 32]],
    public_keys: &[String],
    issued_at: u64,
) -> Result<(), CeremonyError> {
    let text = render(seeds, public_keys, issued_at);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|source| io(path, source))?;
    }
    let mut options = OpenOptions::new();
    options.write(true);
    // 没有 `force` 时用 create_new：检查与创建之间不留一个「刚好被别人放了一份文件」的窗口。
    if path.exists() {
        options.truncate(true);
    } else {
        options.create_new(true);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(SECRET_MODE);
    }
    let mut file = options.open(path).map_err(|source| io(path, source))?;
    file.write_all(text.as_bytes())
        .map_err(|source| io(path, source))?;
    file.sync_all().map_err(|source| io(path, source))?;
    drop(file);
    // `truncate` 沿用旧文件的权限位，所以覆盖写之后要显式设回来。
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(SECRET_MODE))
            .map_err(|source| io(path, source))?;
    }
    Ok(())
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
