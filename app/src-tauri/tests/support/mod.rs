// SPDX-License-Identifier: GPL-3.0-or-later
//! 端到端测试的装配：一个用完即删的节点目录（配置 + 密钥），以及一个串行化用的槽位。
//!
//! 两个测试各自起两条真的 libp2p swarm；CI 的小机器上并行会互相抢 CPU，失败的是调度而不是被测
//! 行为，所以同一进程里一次只让一组跑。

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use meshline_node::keystore::Keystore;
use meshline_node::node::now_ms;
use meshline_node::vault::Vault;

use meshline_app::client::NodeClientApi;
use meshline_app::client::api::ClientApi;

/// 测试专用口令：明显是合成的，不是任何人可能在用的口令。
pub const PASSPHRASE: &str = "meshline-app-test-only-passphrase-1";

/// 建一个已经解锁本端状态库的客户端。
///
/// 测试机器上没有 OS 密钥库，所以外壳会报「锁着」——正是产品在没有密钥库的机器上要走的那条路：
/// 界面问一次口令，交回来，然后节点用这把钥匙打开历史、群、频道与联系人。
pub fn api(config: impl Into<PathBuf>) -> NodeClientApi {
    let client = NodeClientApi::with_config(config);
    client
        .unlock(PASSPHRASE)
        .expect("the test vault unlocks with the test passphrase");
    client
}

/// 单次等待的硬预算。
pub const BUDGET: Duration = Duration::from_secs(90);

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// 把路径渲染成 TOML 基本字符串能装下的内容：Windows 的反斜杠在 `"…"` 里是转义符，
/// `C:\Users\runner` 的 `\U` 不是合法转义，不转义整份配置就读不出来。
fn toml_path(path: &Path) -> String {
    path.display()
        .to_string()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
}

/// 同一进程里一次只让一组节点跑。
pub fn slot() -> std::sync::MutexGuard<'static, ()> {
    static SLOT: OnceLock<Mutex<()>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// 一个用完即删的临时节点目录：配置、密钥与联系人簿都在里面。
pub struct NodeDir(PathBuf);

impl NodeDir {
    /// 建一个空目录。
    pub fn new(name: &str) -> Self {
        let index = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "meshline-app-two-nodes-{name}-{}-{index}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create the node directory");
        Self(dir)
    }

    /// 写一份最小配置（客户端角色，端口交给内核挑），并建好密钥文件。
    pub fn prepare(&self) -> PathBuf {
        let dir = &self.0;
        let text = format!(
            "schema_version = 1\n\
             profile_name = \"app-test\"\n\
             [node]\n\
             roles = [\"client\"]\n\
             data_dir = \"{dir}\"\n\
             keystore = \"file\"\n\
             log_level = \"warn\"\n\
             [network]\n\
             public_addresses = [\"/ip4/127.0.0.1/tcp/0\"]\n\
             [network.nat]\n\
             direct_timeout_ms = 3000\n\
             [transport]\n\
             enabled = [\"internet\"]\n\
             [transport.internet]\n\
             tcp = {{ enabled = true, port = 0 }}\n\
             quic = {{ enabled = false, port = 0 }}\n",
            dir = toml_path(dir)
        );
        let config = dir.join("config.toml");
        std::fs::write(&config, text).expect("write the config");
        let vault =
            Vault::provision_with_passphrase(dir, PASSPHRASE).expect("provision the test vault");
        Keystore::create(&vault, &dir.join("identity.key"), "app-test", now_ms())
            .expect("create keystore");
        config
    }
}

impl Drop for NodeDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// 反复读，直到条件成立或预算用完。多等一会儿不是被测行为，所以这里只给一条预算。
pub fn eventually<T, F>(what: &str, mut check: F) -> T
where
    F: FnMut() -> Option<T>,
{
    let deadline = Instant::now() + BUDGET;
    loop {
        if let Some(value) = check() {
            return value;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}
