// SPDX-License-Identifier: GPL-3.0-or-later
//! 临时目录：每个测试一对独立的配置与密钥文件。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use meshline_node::config::RoleName;
use meshline_node::keystore::Keystore;
use meshline_node::node::now_ms;
use meshline_node::vault::Vault;

/// 测试专用口令：明显是合成的，不是任何人可能在用的口令。
pub const PASSPHRASE: &str = "meshline-test-only-passphrase-1";

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// 把路径渲染成 TOML 基本字符串能装下的内容。
///
/// Windows 的路径分隔符是反斜杠，而 TOML 的 `"…"` 里反斜杠是转义符：`C:\Users\runner` 里的
/// `\U` 不是合法转义，整份配置会读不出来。所以插入之前要转义，而不是直接 `display()`。
pub fn toml_path(path: &Path) -> String {
    path.display()
        .to_string()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
}

/// 一个用完即删的临时目录，里面放两个节点的配置与密钥文件。
pub struct Workspace {
    dir: PathBuf,
}

impl Workspace {
    /// 建一个空目录。
    #[must_use]
    pub fn new() -> Self {
        let index = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("meshline-node-{}-{index}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create the test workspace");
        Self { dir }
    }

    /// 目录本身。
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.dir
    }

    /// 写一份配置，返回它的路径。
    #[must_use]
    pub fn config(&self, name: &str, roles: &[RoleName], relay: bool, storage: bool) -> PathBuf {
        let dir = self.dir.join(name);
        std::fs::create_dir_all(&dir).expect("create the node directory");
        let roles = roles
            .iter()
            .map(|role| format!("\"{}\"", role_text(*role)))
            .collect::<Vec<_>>()
            .join(", ");
        // 端口交给内核挑（`/tcp/0`）：同一进程里多个测试、甚至并发的测试进程，都不会抢到同一个
        // 端口。节点在 `contact_card` 里只公告**已解析**的端口，所以对端拿到的是可以拨的地址。
        let port = 0;
        let relay_section = format!("[relay]\nenabled = {relay}\n");
        let storage_section = format!("[storage]\nenabled = {storage}\n");
        let text = format!(
            "schema_version = 1\n\
             profile_name = \"{name}\"\n\
             [node]\n\
             roles = [{roles}]\n\
             data_dir = \"{dir}\"\n\
             keystore = \"file\"\n\
             log_level = \"warn\"\n\
             [network]\n\
             public_addresses = [\"/ip4/127.0.0.1/tcp/{port}\"]\n\
             [network.nat]\n\
             direct_timeout_ms = 3000\n\
             [transport]\n\
             enabled = [\"internet\"]\n\
             [transport.internet]\n\
             tcp = {{ enabled = true, port = {port} }}\n\
             quic = {{ enabled = false, port = 0 }}\n\
             {relay_section}{storage_section}",
            dir = toml_path(&dir),
        );
        let path = dir.join("config.toml");
        std::fs::write(&path, text).expect("write the config file");
        path
    }

    /// 这个节点目录的钥匙包：第一次调用时用测试口令建好，之后每次解锁拿到同一把钥匙。
    ///
    /// 测试不走 OS 密钥库也不问终端：口令直接给，节点因此可以在一个没有会话总线的 CI 机器上起。
    #[must_use]
    pub fn vault(&self, name: &str) -> Vault {
        let dir = self.dir.join(name);
        std::fs::create_dir_all(&dir).expect("create the node directory");
        if dir.join("vault.toml").exists() {
            return Vault::unlock_with_passphrase(&dir, PASSPHRASE).expect("the test vault opens");
        }
        Vault::provision_with_passphrase(&dir, PASSPHRASE).expect("the test vault is provisioned")
    }

    /// 建一份密钥文件并返回它的路径。
    #[must_use]
    pub fn keystore(&self, name: &str) -> PathBuf {
        let path = self.dir.join(name).join("identity.key");
        Keystore::create(&self.vault(name), &path, name, now_ms()).expect("create the keystore");
        path
    }
}

impl Default for Workspace {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn role_text(role: RoleName) -> &'static str {
    match role {
        RoleName::Client => "client",
        RoleName::Relay => "relay",
        RoleName::Storage => "storage",
        RoleName::Bootstrap => "bootstrap",
    }
}
