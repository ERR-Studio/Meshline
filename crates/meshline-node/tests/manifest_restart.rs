// SPDX-License-Identifier: GPL-3.0-or-later
//! 重启之后整份对象还读得回来：分片在盘上，清单也在盘上。
//!
//! 这是 `durable` 的兑现面：分片活过重启只是前提，第二个前提是「这个标识对应哪一份清单」也活过
//! 重启。这条测试把一个对象写下去、把进程内的东西全部丢掉、按同一份配置重新起一个节点，然后读回
//! 整份密文——中间没有任何一次分片重传。

mod support;

use std::time::Duration;

use meshline_node::Node;
use meshline_node::config::RoleName;
use support::{Workspace, exchange};

/// 每条测试的硬预算。
const BUDGET: Duration = Duration::from_secs(90);

/// 一段「明文」与它的替身密文（逐字节异或：这里只验证接线，真加密归 `meshline-crypto`）。
fn seal(plaintext: &[u8]) -> Vec<u8> {
    plaintext.iter().map(|byte| byte ^ 0xff).collect()
}

fn policy(data: u16, parity: u16) -> meshline_storage::ErasurePolicy {
    meshline_storage::ErasurePolicy::new(data, parity).expect("valid policy")
}

#[tokio::test]
async fn an_object_is_still_readable_after_the_writer_restarts() {
    tokio::time::timeout(BUDGET, async {
        let workspace = Workspace::new();
        let config_a = workspace.config("a", &[RoleName::Client], false, false);
        let config_b = workspace.config("b", &[RoleName::Storage], false, true);
        let _ = workspace.keystore("a");
        let _ = workspace.keystore("b");

        let a = Node::start_with_vault(&config_a, workspace.vault("a"), None)
            .await
            .expect("A starts");
        let b = Node::start_with_vault(&config_b, workspace.vault("b"), None)
            .await
            .expect("B starts");
        exchange(&a, &b).await;

        let sealed = seal(b"the object must survive the process that wrote it");
        let manifest = a
            .store_ciphertext(&sealed, policy(2, 2))
            .await
            .expect("the object is stored across the pair");
        assert_eq!(
            a.storage().is_durable(),
            cfg!(unix),
            "both sides wrote to disk; only Unix can promise it past a power cut"
        );
        assert_eq!(
            a.load_ciphertext(&manifest.blob)
                .await
                .expect("read from the live node")
                .expect("visible")
                .as_bytes(),
            &sealed[..]
        );

        // 进程内的一切在这里被丢掉：清单表、分片表、会话，全都没了。
        a.shutdown().await.expect("A stops cleanly");
        drop(a);

        let restarted = Node::start_with_vault(&config_a, workspace.vault("a"), None)
            .await
            .expect("A restarts from the same data directory");
        exchange(&restarted, &b).await;
        let back = restarted
            .load_ciphertext(&manifest.blob)
            .await
            .expect("the object is found through the restored manifest")
            .expect("it is visible");
        assert_eq!(
            back.as_bytes(),
            &sealed[..],
            "byte for byte, no re-transfer"
        );
        restarted
            .shutdown()
            .await
            .expect("the restarted node stops");
    })
    .await
    .expect("bounded");
}
