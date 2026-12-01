// SPDX-License-Identifier: GPL-3.0-or-later
//! 只凭公开构件就能启动一个节点：私钥文件在那台机器上根本不存在。
//!
//! 这条测试是「私钥文件不在运行期被读」的直接证据，也是「公开构件足以启动」的证据——两者是同一个
//! 动作的两面。

mod support;

use std::time::Duration;

use meshline_node::Node;
use meshline_node::ceremony;
use meshline_node::config::RoleName;
use support::Workspace;
use support::genesis::request;

#[tokio::test]
async fn a_node_boots_from_the_public_artifact_alone() {
    tokio::time::timeout(Duration::from_secs(60), async {
        let workspace = Workspace::new();
        let created = ceremony::create(&request(workspace.path(), false)).expect("the ceremony");
        std::fs::remove_file(&created.secret).expect("remove the secret file");

        let config = workspace.config("solo", &[RoleName::Client], false, false);
        let _ = workspace.keystore("solo");
        let text = std::fs::read_to_string(&config).expect("the config exists");
        let text = text.replace(
            "[network.nat]",
            &format!(
                "genesis = \"{}\"\n[network.nat]",
                support::toml_path(&created.public)
            ),
        );
        std::fs::write(&config, text).expect("rewrite the config");

        let node = Node::start_with_vault(&config, workspace.vault("solo"), None)
            .await
            .expect("the node starts from the public artifact");
        assert_eq!(
            node.join_report().bootstrap_entries,
            meshline_node::ceremony::MIN_ENTRIES,
            "the entries in the ceremony's artifact are the ones discovery loaded"
        );
        assert!(node.is_serving().await);
        node.shutdown().await.expect("clean shutdown");
    })
    .await
    .expect("bounded");
}
