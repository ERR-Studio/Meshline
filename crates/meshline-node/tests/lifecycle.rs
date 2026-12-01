//! 生命周期：按配置启动、打印角色、服务、关停；同一个密钥文件重启后身份不变。

mod support;

use std::time::Duration;

use meshline_node::Node;
use meshline_node::config::RoleName;
use support::{Workspace, start_one};

#[tokio::test]
async fn start_announces_the_configured_roles_and_shutdown_stops_the_serve_loop() {
    tokio::time::timeout(Duration::from_secs(60), async {
        let workspace = Workspace::new();
        let config = workspace.config("solo", &[RoleName::Client], false, false);
        let _ = workspace.keystore("solo");

        let node = Node::start(&config).await.expect("the node starts");
        assert_eq!(node.role_names(), vec![RoleName::Client]);
        assert!(node.is_serving().await, "the serve loop is running");
        assert!(
            node.discovery_plan().uses_dht(),
            "the DHT stage is always part of joining"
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
        let again = Node::start(&config).await.expect("the node restarts");
        assert_eq!(again.identity(), identity);
        assert_eq!(again.node_id(), node_id);
        again.shutdown().await.expect("clean shutdown");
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

        let error = match Node::start(&path).await {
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
