// SPDX-License-Identifier: GPL-3.0-or-later
//! 中继与配置角色：`C-NET-1` 的「先直连」在程序层面成立，且中继能力由角色开关双向切换。

mod support;

use std::time::Duration;

use meshline_internet::{InternetChannel, InternetConfig, Path, RelayMode};
use meshline_message::MessageState;
use meshline_node::Role;
use meshline_node::config::RoleName;
use support::{BUDGET, Pair, Workspace, eventually, roles, session, start_one};

#[tokio::test]
async fn a_relay_disabled_pair_still_exchanges_messages_directly() {
    tokio::time::timeout(Duration::from_secs(90), async {
        // 两个节点都没有 relay 角色，中继在配置里也没有打开。
        let pair = Pair::start().await;
        assert!(!roles(&pair.a).contains(&Role::Relay));
        assert!(!roles(&pair.b).contains(&Role::Relay));

        session(&pair.a, &pair.b).await;
        let id = pair
            .a
            .send_direct(pair.b.identity(), b"direct, no relay", None)
            .await
            .expect("send");
        eventually("the delivery confirmation", || async {
            match pair.a.message_state(&id).await {
                Ok(MessageState::Delivered) => Some(()),
                _ => None,
            }
        })
        .await;

        assert_eq!(
            pair.a.channel().path_of(&pair.b.node_id()),
            Some(Path::Direct),
            "the connection is direct"
        );
        assert_eq!(pair.a.channel().relay_uses(), 0, "no relay was involved");
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn a_client_role_node_refuses_relay_reservations() {
    tokio::time::timeout(Duration::from_secs(60), async {
        let workspace = Workspace::new();
        let node = start_one(&workspace, "client", &[RoleName::Client], false, false).await;
        let target = circuit_target(&node).await;
        let reserving = reserving_client(&target).await;
        let refused = reserving
            .wait_relay_reservation(Duration::from_secs(3))
            .await;
        assert!(
            refused.is_err(),
            "a node whose config does not enable relaying must refuse reservations"
        );
        node.shutdown().await.expect("clean shutdown");
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn a_relay_role_node_accepts_reservations() {
    tokio::time::timeout(Duration::from_secs(60), async {
        let workspace = Workspace::new();
        let node = start_one(
            &workspace,
            "relay",
            &[RoleName::Client, RoleName::Relay],
            true,
            false,
        )
        .await;
        assert!(roles(&node).contains(&Role::Relay));
        let target = circuit_target(&node).await;
        let reserving = reserving_client(&target).await;
        let granted = reserving
            .wait_relay_reservation(BUDGET)
            .await
            .expect("a relay role node accepts the reservation");
        assert!(granted.to_string().contains("p2p-circuit"));
        node.shutdown().await.expect("clean shutdown");
    })
    .await
    .expect("bounded");
}

/// 节点的 `/p2p/<id>` 电路目标：监听地址加上它自己的 peer id。
async fn circuit_target(node: &meshline_node::Node) -> String {
    let address = node
        .channel()
        .wait_listen_address(BUDGET)
        .await
        .expect("the node listens");
    let peer = node
        .channel()
        .peer_id_base58()
        .expect("the channel is started");
    format!("{address}/p2p/{peer}")
}

async fn reserving_client(target: &str) -> InternetChannel {
    // 直接把预留写进传输配置：节点侧没有这个开关，因为一个客户端不应该能「变成」中继。
    let config = InternetConfig::outgoing_only().with_relay(RelayMode::Client {
        reserves_on: vec![target.parse().expect("a valid circuit target")],
    });
    InternetChannel::start(config)
        .await
        .expect("reserving client starts")
}
