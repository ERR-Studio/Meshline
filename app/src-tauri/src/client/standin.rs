// SPDX-License-Identifier: GPL-3.0-or-later
//! 替身实现：内存里的只读样本，**只在测试里编译进来**（`#[cfg(test)]`）。
//!
//! 它曾经是产品里唯一的后端。现在不是了：`lib.rs` 只装配 `NodeClientApi`，这个类型在发布产物里
//! 根本不存在。留着它是为了在不启动节点的单元测试里摆出界面结构，并且把「替身不许假装成功」这条
//! 规矩钉在测试里。
//!
//! 职责划分仍然是硬边界：
//! - 读路径（会话、消息）返回 [`catalogue`] 里的固定样本，界面会标注来源；
//! - 写路径（发消息、加好友、读余额）一律返回「节点未接线」，不模拟加密、不模拟投递、不返回假余额。

use meshline_node::Capability;

use crate::client::api::{ClientApi, ClientApiError};
use crate::client::catalogue;
use crate::client::startup::{NodeStatus, Provenance, RoleOrigin, RoleSnapshot, Startup};
use crate::client::types::{CoinBalance, ContactView, ConversationView, ExchangeMode, MessageView};

/// 内存替身。名字就说明了它是什么。
pub struct StandInClientApi;

impl StandInClientApi {
    /// 构造。无状态，可安全共享。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl Default for StandInClientApi {
    fn default() -> Self {
        Self::new()
    }
}

impl ClientApi for StandInClientApi {
    fn startup(&self) -> Result<Startup, ClientApiError> {
        // 替身不读配置文件、也不启动节点：它展示的角色只是样本的一部分，普通用户设备的默认角色。
        let roles = meshline_node::RoleConfig::client()
            .roles()
            .iter()
            .map(|role| format!("{role:?}").to_lowercase())
            .collect();
        Ok(Startup {
            role: RoleSnapshot {
                roles,
                public_address: None,
                profile_name: None,
                source: "<stand-in>".to_owned(),
                origin: RoleOrigin::Default,
            },
            capabilities: Capability::COMPILED_IN
                .iter()
                .map(|capability| capability_key(*capability).to_owned())
                .collect(),
            node_version: env!("CARGO_PKG_VERSION").to_owned(),
            provenance: Provenance::StandIn,
            node: NodeStatus {
                running: false,
                failure: Some("替身实现不启动节点：这里的数据是样本，不是网络数据".to_owned()),
                failure_kind: None,
                vault_setup: false,
                identity: None,
                node_id: None,
            },
            stand_ins: vec!["StandInClientApi".to_owned()],
        })
    }

    fn conversations(&self) -> Result<Vec<ConversationView>, ClientApiError> {
        Ok(catalogue::conversations())
    }

    fn messages(&self, conversation_id: &str) -> Result<Vec<MessageView>, ClientApiError> {
        catalogue::messages(conversation_id)
            .ok_or_else(|| ClientApiError::not_found("messages", "这个会话"))
    }

    fn send_message(
        &self,
        conversation_id: &str,
        body: &str,
    ) -> Result<MessageView, ClientApiError> {
        if catalogue::messages(conversation_id).is_none() {
            return Err(ClientApiError::not_found("sendMessage", "这个会话"));
        }
        let _ = body.len();
        Err(ClientApiError::not_wired(
            "sendMessage",
            "端侧加密、上链与投递",
        ))
    }

    fn add_contact(&self, mode: ExchangeMode, value: &str) -> Result<ContactView, ClientApiError> {
        let _ = (mode, value.len());
        Err(ClientApiError::not_wired(
            "addContact",
            "校验并保存对端公钥",
        ))
    }

    fn contact_card(&self) -> Result<String, ClientApiError> {
        Err(ClientApiError::not_wired(
            "contactCard",
            "本端联系人卡片由节点签发",
        ))
    }

    fn coin_balance(&self) -> Result<CoinBalance, ClientApiError> {
        Err(ClientApiError::not_wired(
            "coinBalance",
            "余额只由激励链给出",
        ))
    }
}

/// 能力标识，与界面显示用的键一致。
const fn capability_key(capability: Capability) -> &'static str {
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
