//! ClientApi：外壳与 UI 之间的唯一接缝。
//!
//! 数据形状在 [`crate::client::types`]，失败形状在 [`crate::client::errors`]。这里只有 trait：
//! 真实实现在 [`crate::client::node`]（`NodeClientApi`，由一个真的 `meshline_node::Node` 支撑），
//! 测试用的替身在 [`crate::client::standin`]。选哪一个由 `lib.rs` 一处决定，命令层与 UI 都不动。

pub use crate::client::errors::{ClientApiError, ClientApiErrorKind};
pub use crate::client::types::ExchangeMode;

use crate::client::types::{CoinBalance, ContactView, ConversationView, MessageView, Startup};

/// 外壳需要的全部后端能力。
pub trait ClientApi: Send + Sync {
    /// 角色、能力、节点状态与版本。
    ///
    /// # Errors
    ///
    /// 角色配置文件存在但读不出来、写错或与角色规则冲突时，返回
    /// [`ClientApiErrorKind::ConfigInvalid`]。
    ///
    /// [`ClientApiErrorKind::ConfigInvalid`]: crate::client::errors::ClientApiErrorKind::ConfigInvalid
    fn startup(&self) -> Result<Startup, ClientApiError>;

    /// 会话列表。顺序即界面顺序。
    ///
    /// # Errors
    ///
    /// 节点没有起来、联系人簿读不出来时返回错误。空列表只在「确实没有联系人」时出现。
    fn conversations(&self) -> Result<Vec<ConversationView>, ClientApiError>;

    /// 一个会话的消息，按时间升序。
    ///
    /// # Errors
    ///
    /// 会话不存在（不是一个已知联系人）时返回 [`ClientApiErrorKind::NotFound`]。
    ///
    /// [`ClientApiErrorKind::NotFound`]: crate::client::errors::ClientApiErrorKind::NotFound
    fn messages(&self, conversation_id: &str) -> Result<Vec<MessageView>, ClientApiError>;

    /// 发一条消息。
    ///
    /// # Errors
    ///
    /// 对端不是联系人、握手失败、通道发不出去时返回错误。失败不是成功。
    fn send_message(
        &self,
        conversation_id: &str,
        body: &str,
    ) -> Result<MessageView, ClientApiError>;

    /// 保存一次换来的联系人材料（二维码文本或短码）。
    ///
    /// # Errors
    ///
    /// 文本不合法、授权记录验签失败或写不进联系人簿时返回错误。
    fn add_contact(&self, mode: ExchangeMode, value: &str) -> Result<ContactView, ClientApiError>;

    /// 本端的联系人卡片（线下交换的那段文本）。界面把它显示出来，对端拿它加联系人。
    ///
    /// # Errors
    ///
    /// 节点起不来、本端还没有可拨的监听地址时返回错误。
    fn contact_card(&self) -> Result<String, ClientApiError>;

    /// 读 Coin 余额。
    ///
    /// # Errors
    ///
    /// 链客户端还没接通时返回 [`ClientApiErrorKind::StandIn`]，并在 `standIn` 里指名替身实现。
    ///
    /// [`ClientApiErrorKind::StandIn`]: crate::client::errors::ClientApiErrorKind::StandIn
    fn coin_balance(&self) -> Result<CoinBalance, ClientApiError>;
}
