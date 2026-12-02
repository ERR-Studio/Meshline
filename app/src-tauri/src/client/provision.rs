// SPDX-License-Identifier: GPL-3.0-or-later
//! 首次启动写下的默认配置：把 C-ROLE-3 的「普通用户设备默认是客户端」落成一份真文件。
//!
//! 只在**一处**发生：`--config` 与 `MESHLINE_CONFIG` 都没给，平台默认位置也一份文件都没有。安装包
//! 之后的第一次启动因此有一个真节点可起，而不是一屏「找不到角色配置文件」。
//!
//! 已有文件一律不动：不覆盖、不迁移、不补键。这里的职责只有「从零到能用」，改配置是用户的事。
//!
//! 两个值是有意的，不是随手挑的：
//!
//! - `data_dir` 在平台的应用数据目录下，与配置文件分开：配置文件是用户的，状态是应用自己的。
//! - `public_addresses` 只监听回环（端口交给内核挑）。节点在联系人卡片里只写「已解析、非通配」的
//!   地址（`crates/meshline-node/src/ops/contacts.rs` 的 `is_dialable`），而默认的 `0.0.0.0:4001`
//!   会被判成不可拨——第一次启动就会在「联系人卡片」上超时。回环加内核选端口同时解决两件事：
//!   卡片一定拨得通，同一台机器上的第二个实例也不抢端口。要跨机器互连，把这一行换成自己的地址。

use std::path::{Path, PathBuf};

use crate::client::errors::ClientApiError;

/// 一份最小客户端配置。`data_dir` 是本端状态的落点，`config` 里不含任何身份材料。
#[must_use]
pub(crate) fn starter(data_dir: &Path) -> String {
    format!(
        "\
# Meshline 桌面客户端的默认配置（{version}）。
# 角色只从这份文件来（ADR-0013）：删掉它，下次启动会重新写一份默认值。
schema_version = 1
profile_name = \"desktop\"

[node]
roles = [\"client\"]
data_dir = \"{dir}\"
# 设备密钥由本机保管：有 OS 密钥库就用密钥库，没有就由你设的口令派生（ADR-0015）。
keystore = \"file\"

[network]
# 只监听回环，端口由内核分配。要让别的机器连过来，换成自己的地址，例如
# \"/ip4/192.168.1.20/tcp/4001\"（同一台机器上跑第二个实例时，两份配置的端口必须不同）。
public_addresses = [\"/ip4/127.0.0.1/tcp/0\"]

[transport]
enabled = [\"internet\"]
",
        version = concat!("v", env!("CARGO_PKG_VERSION")),
        dir = toml_string(&data_dir.display().to_string()),
    )
}

/// TOML 基本字符串里的转义：Windows 的 `C:\Users\…` 在 `"…"` 里不是合法的 `\\U` 转义。
fn toml_string(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

/// 写一份默认配置，除非那个位置已经有文件。返回配置文件的路径。
///
/// # Errors
///
/// 目录建不出来、或文件写不进去时返回 [`ClientApiErrorKind::ConfigInvalid`]：节点没有配置就起不来，
/// 这条原因必须说清是哪个路径写不进去，而不是留一句「找不到配置」。
///
/// [`ClientApiErrorKind::ConfigInvalid`]: crate::client::api::ClientApiErrorKind::ConfigInvalid
pub(crate) fn ensure(config_path: &Path, data_dir: &Path) -> Result<PathBuf, ClientApiError> {
    if config_path.is_file() {
        return Ok(config_path.to_path_buf());
    }
    let text = starter(data_dir);
    write(config_path, text.as_bytes()).map_err(|error| {
        ClientApiError::config_invalid(format!(
            "首次启动要写的默认配置 {} 写不进去：{error}。\
             可以用 {} 指向一份自己的配置",
            config_path.display(),
            crate::role_config::CONFIG_ENV
        ))
    })?;
    Ok(config_path.to_path_buf())
}

/// 先写临时名再改名：半份配置会被下一次启动当成「文件存在但读不出来」，那是一种更难解释的失败。
fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension("toml.new");
    std::fs::write(&temporary, bytes)?;
    std::fs::rename(&temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("meshline-provision-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create the scratch directory");
        dir
    }

    #[test]
    fn the_starter_config_is_one_the_node_accepts() {
        let dir = scratch("accepts");
        let config = dir.join("config.toml");
        let data = dir.join("data");
        ensure(&config, &data).expect("write the starter config");
        let parsed = meshline_node::config::NodeConfig::load(&config).expect("the node accepts it");
        assert_eq!(parsed.roles(), vec![meshline_node::Role::Client]);
        assert_eq!(parsed.node.data_dir.as_deref(), Some(data.as_path()));
        assert_eq!(
            parsed.network.public_addresses,
            vec!["/ip4/127.0.0.1/tcp/0".to_owned()]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_existing_config_is_never_overwritten() {
        let dir = scratch("existing");
        let config = dir.join("config.toml");
        std::fs::write(&config, "schema_version = 1\n").expect("write the existing file");
        ensure(&config, &dir.join("data")).expect("leaving it alone is not a failure");
        assert_eq!(
            std::fs::read_to_string(&config).expect("read it back"),
            "schema_version = 1\n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_windows_shaped_path_survives_a_round_trip() {
        let dir = scratch("windows-path");
        let config = dir.join("config.toml");
        let data = PathBuf::from(r"C:\Users\raiot\AppData\Local\Meshline");
        ensure(&config, &data).expect("write the starter config");
        let parsed = meshline_node::config::NodeConfig::load(&config).expect("still valid TOML");
        assert_eq!(parsed.node.data_dir.as_deref(), Some(data.as_path()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
