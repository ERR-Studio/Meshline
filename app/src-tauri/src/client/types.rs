//! ClientApi 在线上传输的形状（DTO）。与 `ui/src/api/types.ts` 逐字对应。
//!
//! 枚举都是封闭的：会话类型只有三种（C-CONV-1），消息状态只有三种（C-SM-2），所以「已读」
//! 这类状态在类型层面就不存在（C-MSG-5、B7）。

use serde::Serialize;

pub use crate::client::startup::{NodeStatus, Provenance, RoleOrigin, RoleSnapshot, Startup};

/// 会话类型。恰好三种（C-CONV-1）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ConversationKind {
    /// 一对一。
    Direct,
    /// 多成员。
    Group,
    /// 单向广播。
    Channel,
}

/// 本端身份在会话里的位置。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SelfRole {
    /// 所有者。
    Owner,
    /// 成员。
    Member,
    /// 订阅者：能收，不能发，也不在成员之列。
    Subscriber,
}

/// 会话列表中的一项。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationView {
    /// 会话标识。
    pub id: String,
    /// 会话类型。
    pub kind: ConversationKind,
    /// 标题。
    pub title: String,
    /// 副标题：私聊为对端指纹，群组为成员数，Channel 为订阅者数。
    pub subtitle: String,
    /// 本端在会话里的位置。
    pub self_role: SelfRole,
    /// 最后一条消息的时间；没有消息时为 `None`。
    pub last_message_at_ms: Option<u64>,
}

/// 三态消息状态机。没有「已读」（C-SM-2、C-MSG-5）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum MessageState {
    /// 本地待上链。
    #[serde(rename = "localPendingChain")]
    LocalPendingChain,
    /// 已上链待投递。
    #[serde(rename = "onChainPendingDelivery")]
    OnChainPendingDelivery,
    /// 已投递。不等于已读。
    #[serde(rename = "delivered")]
    Delivered,
}

/// 一条消息。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageView {
    /// 消息标识。
    pub id: String,
    /// 所属会话。
    pub conversation_id: String,
    /// 发送者显示名。
    pub sender_label: String,
    /// 创建时间。
    pub sent_at_ms: u64,
    /// 本地状态。
    pub state: MessageState,
    /// 是否本端发出。
    pub from_self: bool,
    /// 正文。
    pub body: String,
}

/// 一条消息的状态推进。推给界面的事件载荷，字段名与 UI 的 `MessageStateEvent` 一致。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageStateEvent {
    /// 会话标识。
    pub conversation_id: String,
    /// 消息标识。
    pub message_id: String,
    /// 推进后的状态。
    pub state: MessageState,
}

/// 推送被丢掉的通知。界面据此说明本端记录可能不完整。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageGapEvent {
    /// 丢掉的条数。
    pub dropped: u64,
}

/// Coin 余额。
#[derive(Debug, Clone, Serialize)]
pub struct CoinBalance {
    /// 数量。
    pub amount: String,
    /// 单位。
    pub unit: String,
}

/// 加好友的交换方式。规格只有这两种（C-ID-2）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExchangeMode {
    /// 扫描二维码。
    Qr,
    /// 输入短码。
    ShortCode,
}

/// 已保存的联系人。只存在本端（C-ID-1）。
#[derive(Debug, Clone, Serialize)]
pub struct ContactView {
    /// 联系人标识。
    pub id: String,
    /// 本地备注名。
    pub label: String,
    /// 身份指纹。
    pub fingerprint: String,
}

#[cfg(test)]
mod tests;
