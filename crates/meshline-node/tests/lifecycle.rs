// SPDX-License-Identifier: GPL-3.0-or-later
//! 生命周期：按配置启动、打印角色、服务、关停；同一个密钥文件重启后身份不变。

mod support;

use std::time::Duration;

use meshline_node::Node;
use meshline_node::config::NodeConfig;
use meshline_node::config::RoleName;
use support::{Workspace, start_one};

#[tokio::test]
async fn start_announces_the_configured_roles_and_shutdown_stops_the_serve_loop() {
    tokio::time::timeout(Duration::from_secs(60), async {
        let workspace = Workspace::new();
        let config = workspace.config("solo", &[RoleName::Client], false, false);
        let _ = workspace.keystore("solo");

        let node = Node::start_with_vault(&config, workspace.vault("solo"), None)
            .await
            .expect("the node starts");
        assert_eq!(node.role_names(), vec![RoleName::Client]);
        assert!(node.is_serving().await, "the serve loop is running");
        assert!(
            node.discovery_plan().uses_dht(),
            "the DHT stage is always part of joining"
        );
        // 一个节点一个身份：发现层挂的就是节点自己那条通道。
        assert_eq!(
            node.discovery().local(),
            node.node_id(),
            "discovery shares the node's swarm and identity"
        );
        assert!(
            !node.join_report().joined(),
            "no testnet peer is reachable from a test run; that is a running state, not a failure"
        );
        assert!(
            node.channel()
                .local_node()
                .is_some_and(|local| local == node.node_id())
        );

        let identity = node.identity();
        let node_id = node.node_id();
        node.shutdown().await.expect("clean shutdown");
        assert!(!node.is_serving().await, "the serve loop finished");

        // 同一份配置与密钥文件再起一次：身份与节点标识都不变。
        let again = Node::start_with_vault(&config, workspace.vault("solo"), None)
            .await
            .expect("the node restarts");
        assert_eq!(again.identity(), identity);
        assert_eq!(again.node_id(), node_id);
        again.shutdown().await.expect("clean shutdown");
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn a_node_whose_genesis_artifact_is_broken_fails_loudly_at_startup() {
    tokio::time::timeout(Duration::from_secs(60), async {
        let workspace = Workspace::new();
        let _ = start_one(&workspace, "solo", &[RoleName::Client], false, false).await;

        let dir = workspace.path().join("solo");
        let broken = dir.join("genesis.toml");
        std::fs::write(
            &broken,
            "artifact = \"nope\"\nnote = \"nope\"\npublication = \"00\"\ngenesis_keys = []\n",
        )
        .expect("write the broken artifact");
        let path = dir.join("config.toml");
        let text = std::fs::read_to_string(&path).expect("the config exists");
        let text = text.replace(
            "[network.nat]",
            &format!(
                "genesis = \"{}\"\n[network.nat]",
                support::toml_path(&broken)
            ),
        );
        std::fs::write(&path, text).expect("rewrite the config");

        let error = match Node::start_with_vault(&path, workspace.vault("solo"), None).await {
            Ok(_) => panic!("a broken genesis artifact must stop the node"),
            Err(error) => error,
        };
        assert!(
            format!("{error}").contains("genesis"),
            "the error names the genesis material: {error}"
        );
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn a_node_that_names_an_unimplemented_link_fails_loudly_at_startup() {
    tokio::time::timeout(Duration::from_secs(60), async {
        let workspace = Workspace::new();
        let _ = start_one(&workspace, "solo", &[RoleName::Client], false, false).await;

        // 把蓝牙写进配置：这一份二进制还没有 OS 绑定，所以启动必须失败，而不是装作在跑。
        let path = workspace.path().join("solo").join("config.toml");
        let text = std::fs::read_to_string(&path).expect("the config exists");
        let text = text.replace(
            "enabled = [\"internet\"]",
            "enabled = [\"internet\", \"bluetooth\"]",
        );
        std::fs::write(&path, text).expect("rewrite the config");

        let error = match Node::start_with_vault(&path, workspace.vault("solo"), None).await {
            Ok(_) => panic!("bluetooth is not built, so the start must fail"),
            Err(error) => error,
        };
        assert!(
            error.to_string().contains("Bluetooth"),
            "the error names the missing capability: {error}"
        );
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn a_minimal_config_without_a_transport_section_starts() {
    tokio::time::timeout(Duration::from_secs(60), async {
        let workspace = Workspace::new();
        let dir = workspace.path().join("minimal");
        std::fs::create_dir_all(&dir).expect("create the node directory");
        let text = format!(
            "schema_version = 1\n[node]\nroles = [\"client\"]\ndata_dir = \"{}\"\n",
            support::toml_path(&dir)
        );
        let config = dir.join("config.toml");
        std::fs::write(&config, text).expect("write the config file");
        let _ = workspace.keystore("minimal");

        // 省略 [transport] 的合法配置必须能起来：默认值只能是这条二进制真的能装配的那一组链路。
        let parsed = NodeConfig::load(&config).expect("the minimal config is valid");
        assert_eq!(parsed.roles(), vec![meshline_node::Role::Client]);
        let node = Node::start_with_vault(&config, workspace.vault("minimal"), None)
            .await
            .expect("a minimal client starts");
        assert!(node.is_serving().await);
        node.shutdown().await.expect("clean shutdown");
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn the_default_storage_plane_refuses_writes_instead_of_pretending() {
    tokio::time::timeout(Duration::from_secs(60), async {
        let workspace = Workspace::new();
        // start_one 走生产路径：没有注入的存储面。
        let node = start_one(&workspace, "solo", &[RoleName::Client], false, false).await;
        assert!(
            !node.storage().is_durable(),
            "a node that has written nothing across peers is not durable"
        );
        let handle = meshline_node::storage::StorageHandle(std::sync::Arc::clone(node.storage()));
        use meshline_message::{BlobPort, SealedBytes};
        let error = handle
            .put(&SealedBytes::from_sealed(vec![1, 2, 3]))
            .expect_err("no durable backend, no write");
        assert!(
            error.to_string().contains("storage peers"),
            "the refusal names what is missing: {error}"
        );
        node.shutdown().await.expect("clean shutdown");
    })
    .await
    .expect("bounded");
}
