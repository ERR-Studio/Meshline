// SPDX-License-Identifier: GPL-3.0-or-later
//! ClientApi：外壳与 UI 之间的唯一接缝。
//!
//! 数据形状在 [`crate::client::types`]，失败形状在 [`crate::client::errors`]。这里只有 trait：真实实现在
//! [`crate::client::node`]（背后是一个真的 `meshline_node::Node`），替身在 [`crate::client::standin`]。

pub use crate::client::errors::{ClientApiError, ClientApiErrorKind};
pub use crate::client::types::ExchangeMode;

use crate::client::types::{
    CoinBalance, ContactView, ConversationDetail, ConversationView, MessagePage, MessageView,
    Startup,
};

/// 一个后端没有这条能力时的回答：需要真实节点，不假装成功。
fn not_wired(operation: &str, needs: &str) -> ClientApiError {
    ClientApiError::not_wired(operation, needs)
}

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

    /// 用一次口令解锁本端状态库（没有 OS 密钥库的机器上才用到）。
    ///
    /// 口令错了返回 `VaultLocked`（可以重输）；文件被改过返回 `VaultTampered`（重输不会打开它）。
    fn unlock(&self, _passphrase: &str) -> Result<(), ClientApiError> {
        Err(ClientApiError::not_wired("unlock", "本端状态落盘加密"))
    }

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

    /// 一个会话的一页历史：`after` 为空表示从头取，返回的 `next` 是下一页的游标。
    ///
    /// # Errors
    ///
    /// 会话不存在、或落盘的历史读不出来时返回错误。空历史是合法结果，界面显示空状态。
    fn messages_page(
        &self,
        conversation_id: &str,
        after: Option<u64>,
    ) -> Result<MessagePage, ClientApiError> {
        let _ = (conversation_id, after);
        Err(not_wired("messagesPage", "按游标翻页的历史"))
    }

    /// 一个会话的细节：成员、所有者与标题。
    ///
    /// # Errors
    ///
    /// 会话不存在时返回 `NotFound`。
    fn conversation(&self, conversation_id: &str) -> Result<ConversationDetail, ClientApiError> {
        let _ = conversation_id;
        Err(not_wired("conversation", "会话成员"))
    }

    /// 以所有者身份在一个 Channel 上发布。订阅者没有这条路径（C-CONV-3）。
    ///
    /// # Errors
    ///
    /// 本端不是这个频道的所有者、或发布链上任何一步失败时返回错误。
    fn publish(&self, conversation_id: &str, body: &str) -> Result<MessageView, ClientApiError> {
        let _ = (conversation_id, body);
        Err(not_wired("publish", "频道密钥"))
    }

    /// 建一个群，成员由身份标识给出。
    ///
    /// # Errors
    ///
    /// 某个成员不是联系人、或记录发不出去时返回错误。
    fn create_group(
        &self,
        name: &str,
        members: &[String],
    ) -> Result<ConversationDetail, ClientApiError> {
        let _ = (name, members);
        Err(not_wired("createGroup", "群主密钥签名的群记录"))
    }

    /// 改群名。只有群主的记录会被接受。
    ///
    /// # Errors
    ///
    /// 本端不是群主、或记录发不出去时返回错误。
    fn rename_group(
        &self,
        conversation_id: &str,
        name: &str,
    ) -> Result<ConversationDetail, ClientApiError> {
        let _ = (conversation_id, name);
        Err(not_wired("renameGroup", "群主密钥"))
    }

    /// 把一个身份加进群。
    ///
    /// # Errors
    ///
    /// 本端不是群主、对方不是联系人、或记录发不出去时返回错误。
    fn add_group_member(
        &self,
        conversation_id: &str,
        member: &str,
    ) -> Result<ConversationDetail, ClientApiError> {
        let _ = (conversation_id, member);
        Err(not_wired("addGroupMember", "群主密钥"))
    }

    /// 把一个身份移出群。
    ///
    /// # Errors
    ///
    /// 本端不是群主、或记录发不出去时返回错误。
    fn remove_group_member(
        &self,
        conversation_id: &str,
        member: &str,
    ) -> Result<ConversationDetail, ClientApiError> {
        let _ = (conversation_id, member);
        Err(not_wired("removeGroupMember", "群主密钥"))
    }

    /// 建一个 Channel，并把它分发给自己指定的订阅者。
    ///
    /// # Errors
    ///
    /// 订阅者不是联系人、或还没交换过密钥材料时返回错误。
    fn create_channel(
        &self,
        name: &str,
        subscribers: &[String],
    ) -> Result<ConversationDetail, ClientApiError> {
        let _ = (name, subscribers);
        Err(not_wired("createChannel", "频道密钥"))
    }

    /// 请频道所有者分发密钥给自己。请求发出不等于订阅成功。
    ///
    /// # Errors
    ///
    /// 所有者不是联系人、或请求发不出去时返回错误。
    fn subscribe_channel(&self, owner: &str, channel: &str) -> Result<(), ClientApiError> {
        let _ = (owner, channel);
        Err(not_wired("subscribeChannel", "频道分发信封"))
    }

    /// 读 Coin 余额。
    ///
    /// # Errors
    ///
    /// 链客户端还没接通时返回 [`ClientApiErrorKind::StandIn`]，并在 `standIn` 里指名替身实现。
    ///
    /// [`ClientApiErrorKind::StandIn`]: crate::client::errors::ClientApiErrorKind::StandIn
    fn coin_balance(&self) -> Result<CoinBalance, ClientApiError>;
}
