// SPDX-License-Identifier: GPL-3.0-or-later
//! 一对**各自装配真分片后端**的节点：不经注入，存储面就是节点按联系人簿做放置的那一个。

use std::sync::Arc;

use meshline_node::Node;
use meshline_node::config::RoleName;

use super::{Workspace, exchange, swarm_slot};

/// 一对**各自装配真分片后端**的节点：不经注入，存储面就是节点自己按联系人簿做放置的那一个。
pub struct Own {
    /// 目录，drop 时删除。
    pub workspace: Workspace,
    /// 节点 A。
    pub a: Arc<Node>,
    /// 节点 B；[`Own::stop_b`] 会把它整个丢掉。
    pub b: Option<Arc<Node>>,
    /// 在测试进程内串行化「起 swarm」。
    _slot: tokio::sync::OwnedMutexGuard<()>,
}

impl Own {
    /// 起两个客户端角色的节点（都不承接分片），并交换联系人。
    ///
    /// 用来验证一件本来就该失败、但要**快速且说清楚**地失败的事：落点里没有会收分片的对端。
    pub async fn start_clients() -> Self {
        Self::start_with_roles(&[RoleName::Client], &[RoleName::Client]).await
    }

    /// 起两个客户端角色、各带真实分片后端的节点，并交换联系人。
    pub async fn start() -> Self {
        Self::start_with_roles(&[RoleName::Client], &[RoleName::Storage]).await
    }

    async fn start_with_roles(a_roles: &[RoleName], b_roles: &[RoleName]) -> Self {
        let slot = tokio::sync::Mutex::lock_owned(swarm_slot().clone()).await;
        let workspace = Workspace::new();
        let config_a = workspace.config("a", a_roles, false, false);
        let config_b = workspace.config("b", b_roles, false, b_roles.contains(&RoleName::Storage));
        let _ = workspace.keystore("a");
        let _ = workspace.keystore("b");
        let a = Node::start_with_vault(&config_a, workspace.vault("a"), None)
            .await
            .expect("node a starts");
        let b = Node::start_with_vault(&config_b, workspace.vault("b"), None)
            .await
            .expect("node b starts");
        exchange(&a, &b).await;
        Self {
            workspace,
            a,
            b: Some(b),
            _slot: slot,
        }
    }

    /// 节点 B。
    ///
    /// # Panics
    ///
    /// B 已经被 [`Own::stop_b`] 停掉时 panic：调用顺序是测试自己的责任。
    #[must_use]
    pub fn b(&self) -> &Arc<Node> {
        self.b.as_ref().expect("B is still up")
    }

    /// 让 B 彻底下线：停服务循环，并把节点的全部句柄（含它的通道与连接）一起丢掉。
    pub async fn stop_b(&mut self) {
        if let Some(b) = self.b.take() {
            b.shutdown().await.expect("B stops cleanly");
            drop(b);
        }
    }
}
