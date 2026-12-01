// SPDX-License-Identifier: GPL-3.0-or-later
//! 服务循环的启动与启动日志。
//!
//! 从 [`Node::start`] 里拆出来的一步：装配完毕之后，节点要做三件事——把启动状态写进日志、起服务
//! 循环、以及给运行期留下同一个日志出口。它们都不改变装配顺序，只是「这个节点开始服务了」。

use std::sync::Arc;

use crate::config::LogLevel;
use crate::node::{Node, discovery};

impl Node {
    /// 起服务循环。关停信号在循环启动之前就订阅好：一次「刚起来就关停」不该被漏掉。
    pub(crate) async fn spawn_serve(self: &Arc<Self>) {
        let shutdown = self.shutdown.subscribe();
        let node = Arc::clone(self);
        let handle = tokio::spawn(async move { crate::serve::run(node, shutdown).await });
        *self.serving.lock().await = Some(handle);
    }

    /// 把这一句启动状态写进日志：角色、节点标识与这一次的入网结果。
    pub(crate) fn announce_startup(&self) {
        let roles = self
            .role_names()
            .iter()
            .map(|role| format!("{role:?}").to_lowercase())
            .collect::<Vec<_>>()
            .join(", ");
        self.log(
            LogLevel::Info,
            &format!(
                "{} active: roles [{roles}], node {}",
                self.config
                    .profile_name
                    .as_deref()
                    .unwrap_or("meshline-node"),
                self.local_node
            ),
        );
        self.log(
            LogLevel::Info,
            &discovery::announcement(&self.discovery_plan, &self.join),
        );
    }

    pub(crate) fn log(&self, level: LogLevel, message: &str) {
        if level <= self.config.node.log_level {
            eprintln!("meshline node {}: {message}", self.local_node);
        }
    }
}
