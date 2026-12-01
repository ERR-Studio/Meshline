// SPDX-License-Identifier: GPL-3.0-or-later
//! 联系人卡片：本端必须公告一个**拨得通**的地址，且不挑传输。

mod support;

use std::time::Duration;

use meshline_node::Node;
use support::Workspace;

/// 只开 QUIC 的节点也要能给出联系人卡片。
///
/// 判据是「端口已解析、不是通配地址」，不是「TCP」。把 TCP 关掉、只留 QUIC 是合法配置，此时
/// 之前那份只认 TCP 的过滤器会让 `contact_card` 一直等到预算耗尽、报超时。
#[tokio::test]
async fn a_quic_only_node_still_produces_a_dialable_contact_card() {
    tokio::time::timeout(Duration::from_secs(60), async {
        let workspace = Workspace::new();
        let dir = workspace.path().join("quic-only");
        std::fs::create_dir_all(&dir).expect("the node directory");
        let config = dir.join("config.toml");
        std::fs::write(
            &config,
            format!(
                "schema_version = 1\n\
                 profile_name = \"quic-only\"\n\
                 [node]\n\
                 roles = [\"client\"]\n\
                 data_dir = \"{dir}\"\n\
                 keystore = \"file\"\n\
                 log_level = \"warn\"\n\
                 [network]\n\
                 public_addresses = [\"/ip4/127.0.0.1/udp/0/quic-v1\"]\n\
                 [transport]\n\
                 enabled = [\"internet\"]\n\
                 [transport.internet]\n\
                 tcp = {{ enabled = false, port = 0 }}\n\
                 quic = {{ enabled = true, port = 0 }}\n",
                dir = support::toml_path(&dir),
            ),
        )
        .expect("write the config");
        let _ = workspace.keystore("quic-only");

        let node = Node::start_with_vault(&config, workspace.vault("quic-only"), None)
            .await
            .expect("the node starts");
        let card = node.contact_card().await.expect("a contact card");
        assert!(
            card.contains("/quic-v1"),
            "the card advertises the QUIC endpoint: {card}"
        );
        assert!(
            !card.contains("/tcp/0") && !card.contains("/udp/0"),
            "the card never advertises an unresolved port: {card}"
        );
        node.shutdown().await.expect("clean shutdown");
    })
    .await
    .expect("bounded");
}
