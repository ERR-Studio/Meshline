// SPDX-License-Identifier: GPL-3.0-or-later
//! `NodeClientApi`：外壳唯一的真实实现，背后是一个真的 `meshline_node::Node`。
//!
//! 每条路径都走节点自己的实现，外壳不重做业务判断：
//! - 角色与联系人来自节点解析过的配置与联系人簿（`NodeConfig`、`ContactBook`）；
//! - 发送走 `Node::open_direct` + `Node::send_direct`（群组走 `Node::send_group`，Channel 所有者走
//!   `Node::publish`），三态状态由节点写进历史的那条记录回答；
//! - 加好友交给 `Node::add_contact`，它验签并落盘；
//! - 只有 Coin 余额还是替身，名字写在 [`balance::IncentiveClientStandIn::NAME`] 里，界面会显示它。
//!
//! 消息历史由节点负责：它把每条消息写进 `data_dir/history/` 下的只追加日志，外壳按游标翻页读。
//! 进程重启之后历史仍在，界面读到的就是重启前那些。

mod balance;
mod client;
mod config;
mod error;
mod handshake;
mod host;
mod manage;
mod pump;
mod read;
mod session;
mod traffic;
mod view;
mod write;

use std::path::PathBuf;

use meshline_node::Capability;

use self::host::NodeHost;
use crate::client::errors::ClientApiError;

pub(crate) use pump::UiEvent;

/// 由真实节点支撑的客户端。
pub struct NodeClientApi {
    host: std::sync::Arc<NodeHost>,
}

impl NodeClientApi {
    /// 按 ADR-0013 §1 的顺序找配置。找不到配置文件不在这里报错：`startup` 会如实说明。
    #[must_use]
    pub fn new() -> Self {
        Self::prepare(config::resolve())
    }

    /// 用指定的一份配置。测试与 `--config` 走这条路。
    #[must_use]
    pub fn with_config(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        Self::prepare(config::read(&path))
    }

    fn prepare(profile: Result<config::NodeProfile, ClientApiError>) -> Self {
        Self {
            host: std::sync::Arc::new(NodeHost::new(profile)),
        }
    }

    /// 本端的联系人材料（二维码文本）。对端拿它来交换联系人。
    ///
    /// # Errors
    ///
    /// 节点起不来、本端还没有可拨的监听地址时返回错误。
    fn card(&self) -> Result<String, ClientApiError> {
        self.host.run(async {
            let node = self.host.ensure_node().await?;
            node.contact_card()
                .await
                .map_err(|error| error::node_failure("contactCard", &error))
        })
    }

    /// 把节点推过来的事件交给界面。在第一次读数据之前调用（外壳在窗口建好时接上）。
    pub(crate) fn forward_to<F>(&self, sink: F)
    where
        F: Fn(UiEvent) + Send + Sync + 'static,
    {
        self.host.set_sink(std::sync::Arc::new(sink));
    }

    /// 本端身份标识（十六进制）。对端看到的会话标识就是它。
    ///
    /// # Errors
    ///
    /// 节点起不来时返回错误。
    pub fn identity_id(&self) -> Result<String, ClientApiError> {
        self.host.run(async {
            let node = self.host.ensure_node().await?;
            Ok(node.identity().to_string())
        })
    }
}

impl Default for NodeClientApi {
    fn default() -> Self {
        Self::new()
    }
}

/// 能力标识，与界面显示用的键一致。
fn capability_key(capability: Capability) -> &'static str {
    match capability {
        Capability::Messaging => "messaging",
        Capability::FileStorage => "file-storage",
        Capability::Relay => "relay",
        Capability::Hosting => "hosting",
        Capability::Discovery => "discovery",
        Capability::ContributionReporting => "contribution-reporting",
    }
}

#[cfg(test)]
mod tests;
