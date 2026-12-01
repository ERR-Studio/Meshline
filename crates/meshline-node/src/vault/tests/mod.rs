// SPDX-License-Identifier: GPL-3.0-or-later
//! 落盘加密的四件事：每份状态文件都能原样读回；拿错钥匙或被改过的文件一律失败；口令错了要能
//! 和「文件坏了」分开；明文迁移保留每一条记录、可以重复跑、失败时原文件仍在。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::Vault;

/// 测试专用口令：明显是合成的，不是任何人可能在用的口令。
const TEST_PASSPHRASE: &str = "meshline-test-only-passphrase-1";

/// 另一条同样合成的口令，用来验证「口令不对」这条路。
const TEST_PASSPHRASE_WRONG: &str = "meshline-test-only-passphrase-2";

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "meshline-vault-{}-{}-{name}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn vault(dir: &Path) -> Vault {
    Vault::provision_with_passphrase(dir, TEST_PASSPHRASE).expect("a vault is provisioned")
}

mod migration;
mod properties;
mod sealing;
mod source;
