//! ClientApi：外壳与 UI 之间的唯一接缝，以及它的失败形状。
//!
//! 数据形状在 [`crate::client::types`]。这里只有 trait 与错误：写路径在真实节点接线之前统一返回
//! `node-not-wired`，没有假加密、假网络、假成功。

use serde::Serialize;

use crate::client::types::{CoinBalance, ContactView, ConversationView, MessageView, Startup};

pub use crate::client::types::ExchangeMode;

/// 失败的类别。UI 按类别给固定文案，不解析后端字符串。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClientApiErrorKind {
    /// 这件事需要真实节点。
    NodeNotWired,
    /// 外壳没提供后端。
    ShellUnavailable,
    /// 要求的对象不存在。
    NotFound,
    /// 角色配置文件读不出来或写错了。
    ConfigInvalid,
    /// 调用方给的参数不合法。
    InvalidRequest,
}

/// 一次 ClientApi 调用的失败。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientApiError {
    /// 类别。
    pub kind: ClientApiErrorKind,
    /// 被拒绝的操作名。
    pub operation: String,
    /// 给人看的说明。
    pub detail: String,
}

impl ClientApiError {
    /// 「这件事需要真实节点」。替身实现不假装成功，所以这条错误是写路径的唯一答复。
    ///
    /// `needs` 说明这件事为什么必须由节点来做，界面把它原样显示出来。
    #[must_use]
    pub fn not_wired(operation: &str, needs: &str) -> Self {
        Self {
            kind: ClientApiErrorKind::NodeNotWired,
            operation: operation.to_owned(),
            detail: format!(
                "{operation} 需要真实节点：{needs}，由 meshline-node 负责，外壳里的替身实现不做假成功。"
            ),
        }
    }

    /// 要求的对象不存在。
    #[must_use]
    pub fn not_found(operation: &str, what: &str) -> Self {
        Self {
            kind: ClientApiErrorKind::NotFound,
            operation: operation.to_owned(),
            detail: format!("{operation} 找不到 {what}。"),
        }
    }

    /// 调用参数不合法。
    #[must_use]
    pub fn invalid_request(operation: &str, detail: String) -> Self {
        Self {
            kind: ClientApiErrorKind::InvalidRequest,
            operation: operation.to_owned(),
            detail,
        }
    }

    /// 角色配置读不出来。绝不退回一个猜出来的角色。
    #[must_use]
    pub fn config_invalid(detail: String) -> Self {
        Self {
            kind: ClientApiErrorKind::ConfigInvalid,
            operation: "startup".to_owned(),
            detail,
        }
    }
}

/// 外壳需要的全部后端能力。
///
/// 只有一个真实实现的位置：现在由 [`crate::client::StandInClientApi`] 占着，真实节点接线后由
/// 节点适配层实现，命令层与 UI 都不动。
pub trait ClientApi: Send + Sync {
    /// 角色、能力与版本。
    ///
    /// # Errors
    ///
    /// 角色配置文件存在但读不出来、写错或与角色规则冲突时，返回
    /// [`ClientApiErrorKind::ConfigInvalid`]。
    fn startup(&self) -> Result<Startup, ClientApiError>;

    /// 会话列表。
    ///
    /// # Errors
    ///
    /// 读不到本端状态时返回错误；空列表是合法结果。
    fn conversations(&self) -> Result<Vec<ConversationView>, ClientApiError>;

    /// 一个会话的消息，按时间升序。
    ///
    /// # Errors
    ///
    /// 会话不存在时返回 [`ClientApiErrorKind::NotFound`]。
    fn messages(&self, conversation_id: &str) -> Result<Vec<MessageView>, ClientApiError>;

    /// 发一条消息。
    ///
    /// # Errors
    ///
    /// 真实节点接线之前一律返回 [`ClientApiErrorKind::NodeNotWired`]。
    fn send_message(
        &self,
        conversation_id: &str,
        body: &str,
    ) -> Result<MessageView, ClientApiError>;

    /// 保存一次换来的公钥。
    ///
    /// # Errors
    ///
    /// 真实节点接线之前一律返回 [`ClientApiErrorKind::NodeNotWired`]。
    fn add_contact(&self, mode: ExchangeMode, value: &str) -> Result<ContactView, ClientApiError>;

    /// 读 Coin 余额。
    ///
    /// # Errors
    ///
    /// 真实节点接线之前一律返回 [`ClientApiErrorKind::NodeNotWired`]。
    fn coin_balance(&self) -> Result<CoinBalance, ClientApiError>;
}
