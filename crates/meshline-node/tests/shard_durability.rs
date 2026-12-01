// SPDX-License-Identifier: GPL-3.0-or-later
//! 本端那一份分片真的在盘上：节点停掉之后，同一个目录里的字节还能按同一个键读回来。
//!
//! 对象的**清单**仍留在进程里，所以「重启之后按标识再读一遍整份对象」还不成立（见 crate 文档
//! 的「还没有做的」）。这条测试盯的是它的前提：分片本身已经活得过重启了。

mod support;

use std::time::Duration;

use meshline_storage::{ErasurePolicy, ShardStore};
use support::Own;

/// 每条测试的硬预算。
const BUDGET: Duration = Duration::from_secs(60);

/// 一段「明文」与它的替身密文（逐字节异或：这里只验证接线，真加密归 `meshline-crypto`）。
fn seal(plaintext: &[u8]) -> Vec<u8> {
    plaintext.iter().map(|byte| byte ^ 0xff).collect()
}

fn policy(data: u16, parity: u16) -> ErasurePolicy {
    ErasurePolicy::new(data, parity).expect("valid policy")
}

#[tokio::test]
async fn the_local_share_is_still_on_disk_at_the_same_keys_after_the_node_stops() {
    tokio::time::timeout(BUDGET, async {
        let pair = Own::start().await;
        let a = pair.a.node_id();
        let sealed = seal(b"the local share must outlive the process that wrote it");
        let manifest = pair
            .a
            .store_ciphertext(&sealed, policy(2, 2))
            .await
            .expect("the object is stored across the pair");
        let mut kept = Vec::new();
        for layout in &manifest.stripes {
            for slot in &layout.slots {
                if slot.node == a {
                    kept.push((
                        manifest.key(layout.index, slot.index),
                        slot.digest,
                        layout.shard_bytes as usize,
                    ));
                }
            }
        }
        assert!(!kept.is_empty(), "A keeps a share of its own");

        // 节点停掉，再用同一份目录重新打开一个分片仓库：盘上的字节才是「活过重启」的证据。
        pair.a.shutdown().await.expect("A stops cleanly");
        let root = pair.workspace.path().join("a").join("shards");
        let reopened =
            meshline_storage::FileShardStore::open(&root).expect("reopen A's shard directory");
        // 盘上的字节在两台机器上都读得回来（下面的循环就是证据）；Windows 只是签不出「掉电之后
        // 还在」这一档，所以它的答案是假。
        assert_eq!(reopened.survives_power_loss(), cfg!(unix));
        for (key, digest, len) in kept {
            let bytes = reopened
                .get(&a, &key, digest, len)
                .await
                .expect("the shard reads back")
                .expect("the shard is still there");
            assert_eq!(
                bytes.len(),
                len,
                "the file has the size the manifest recorded"
            );
        }
    })
    .await
    .expect("bounded");
}
