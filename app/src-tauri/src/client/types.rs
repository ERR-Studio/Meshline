//! ClientApi 在线上传输的形状（DTO）。与 `ui/src/api/types.ts` 逐字对应。
//!
//! 枚举都是封闭的：会话类型只有三种（C-CONV-1），消息状态只有三种（C-SM-2），所以「已读」
//! 这类状态在类型层面就不存在（C-MSG-5、B7）。

use serde::Serialize;

/// 角色配置的来源：文件，或普通用户设备的默认值。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RoleOrigin {
    /// 从配置文件读到。
    File,
    /// 文件不存在，按 C-ROLE-3 以客户端角色启动。
    Default,
}

/// 数据来源。`stand-in` 时界面必须持续标注，避免把样本当成真实网络数据。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Provenance {
    /// 真实节点。
    #[serde(rename = "node")]
    Node,
    /// 明确标注的内存替身实现。
    #[serde(rename = "stand-in")]
    StandIn,
}

/// 启动画面需要的角色信息。角色只能来自配置文件或默认值，没有命令行开关这条路。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleSnapshot {
    /// 已启用的角色，客户端始终在其中。
    pub roles: Vec<String>,
    /// 配置里声明的第一条公网地址（multiaddr）。
    pub public_address: Option<String>,
    /// 配置里的人类可读标签，只用于显示。
    pub profile_name: Option<String>,
    /// 角色取自哪个路径。
    pub source: String,
    /// 来源方式。
    pub origin: RoleOrigin,
}

/// 启动快照。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Startup {
    /// 角色。
    pub role: RoleSnapshot,
    /// 编译进这份二进制的全部能力，与角色无关（C-ROLE-4）。
    pub capabilities: Vec<String>,
    /// 节点版本。
    pub node_version: String,
    /// 数据来源。
    pub provenance: Provenance,
}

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
