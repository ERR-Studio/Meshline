//! 唯一的 [`ClientApi`] 实现：内存替身。
//!
//! 它的名字就说明了自己是什么。职责划分是硬边界：
//! - 读路径（会话、消息）返回 [`catalogue`] 里的固定样本，界面会标注来源；
//! - 写路径（发消息、加好友、读余额）一律返回「节点未接线」，不模拟加密、不模拟投递、不返回假余额；
//! - 角色来自配置文件，不是常量，也不是命令行参数（C-ROLE-3）。

use meshline_node::Capability;

use crate::client::api::{ClientApi, ClientApiError};
use crate::client::catalogue;
use crate::client::types::{
    CoinBalance, ContactView, ConversationView, ExchangeMode, MessageView, Provenance, Startup,
};
use crate::role_config;

/// 内存替身：真实节点接线之前的唯一实现。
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
        Ok(Startup {
            role: role_config::load()?,
            capabilities: Capability::COMPILED_IN
                .iter()
                .map(|capability| capability_key(*capability).to_owned())
                .collect(),
            node_version: env!("CARGO_PKG_VERSION").to_owned(),
            provenance: Provenance::StandIn,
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
mod tests {
    use super::*;

    fn stand_in() -> StandInClientApi {
        StandInClientApi::new()
    }

    #[test]
    fn sends_are_refused_and_never_faked() {
        let error = stand_in()
            .send_message(catalogue::DIRECT, "你好")
            .expect_err("send must not succeed");
        assert_eq!(
            error.kind,
            crate::client::api::ClientApiErrorKind::NodeNotWired
        );
        assert_eq!(error.operation, "sendMessage");
    }

    #[test]
    fn a_channel_send_is_refused_too() {
        let error = stand_in()
            .send_message(catalogue::CHANNEL, "订阅者不该有回复入口")
            .expect_err("channel send must not succeed");
        assert_eq!(
            error.kind,
            crate::client::api::ClientApiErrorKind::NodeNotWired
        );
    }

    #[test]
    fn contacting_and_balance_are_refused() {
        for mode in [ExchangeMode::Qr, ExchangeMode::ShortCode] {
            let error = stand_in()
                .add_contact(mode, "abc")
                .expect_err("contact must fail");
            assert_eq!(
                error.kind,
                crate::client::api::ClientApiErrorKind::NodeNotWired
            );
        }
        let error = stand_in().coin_balance().expect_err("balance must fail");
        assert_eq!(
            error.kind,
            crate::client::api::ClientApiErrorKind::NodeNotWired
        );
    }

    #[test]
    fn reads_answer_with_the_stand_in_catalogue() {
        let conversations = stand_in().conversations().expect("conversations");
        assert_eq!(conversations.len(), 4);
        let messages = stand_in().messages(catalogue::DIRECT).expect("messages");
        assert_eq!(messages.len(), 3);
        let missing = stand_in().messages("conv-nope").expect_err("missing");
        assert_eq!(
            missing.kind,
            crate::client::api::ClientApiErrorKind::NotFound
        );
    }

    #[test]
    fn startup_reports_the_stand_in_provenance_and_every_compiled_capability() {
        let startup = stand_in().startup().expect("startup");
        assert_eq!(startup.provenance, Provenance::StandIn);
        assert_eq!(startup.capabilities.len(), Capability::COMPILED_IN.len());
        assert!(startup.role.roles.contains(&"client".to_owned()));
    }
}
