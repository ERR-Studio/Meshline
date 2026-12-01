// SPDX-License-Identifier: GPL-3.0-or-later
//! [`ClientApi`] 的唯一实现：每个方法只做一次转发，判断都在 [`super::read`]、[`super::write`] 与
//! [`super::manage`]。
//!
//! 这一层薄是刻意的：接缝的形状与 UI 一一对应，多一行判断就会在下一条后端上重复一遍。

use super::NodeClientApi;
use crate::client::api::ClientApi;
use crate::client::errors::ClientApiError;
use crate::client::types::{
    CoinBalance, ContactView, ConversationDetail, ConversationView, ExchangeMode, MessagePage,
    MessageView, Startup,
};

impl ClientApi for NodeClientApi {
    fn startup(&self) -> Result<Startup, ClientApiError> {
        self.snapshot()
    }

    fn unlock(&self, passphrase: &str) -> Result<(), ClientApiError> {
        self.host.unlock(passphrase)
    }

    fn conversations(&self) -> Result<Vec<ConversationView>, ClientApiError> {
        self.conversation_views()
    }

    fn messages(&self, conversation_id: &str) -> Result<Vec<MessageView>, ClientApiError> {
        self.transcript_of(conversation_id)
    }

    fn messages_page(
        &self,
        conversation_id: &str,
        after: Option<u64>,
    ) -> Result<MessagePage, ClientApiError> {
        self.page_of(conversation_id, after)
    }

    fn conversation(&self, conversation_id: &str) -> Result<ConversationDetail, ClientApiError> {
        self.detail_of(conversation_id)
    }

    fn send_message(
        &self,
        conversation_id: &str,
        body: &str,
    ) -> Result<MessageView, ClientApiError> {
        self.deliver(conversation_id, body)
    }

    fn publish(&self, conversation_id: &str, body: &str) -> Result<MessageView, ClientApiError> {
        self.publish(conversation_id, body)
    }

    fn create_group(
        &self,
        name: &str,
        members: &[String],
    ) -> Result<ConversationDetail, ClientApiError> {
        self.create_group(name, members)
    }

    fn rename_group(
        &self,
        conversation_id: &str,
        name: &str,
    ) -> Result<ConversationDetail, ClientApiError> {
        self.rename_group(conversation_id, name)
    }

    fn add_group_member(
        &self,
        conversation_id: &str,
        member: &str,
    ) -> Result<ConversationDetail, ClientApiError> {
        self.add_group_member(conversation_id, member)
    }

    fn remove_group_member(
        &self,
        conversation_id: &str,
        member: &str,
    ) -> Result<ConversationDetail, ClientApiError> {
        self.remove_group_member(conversation_id, member)
    }

    fn create_channel(
        &self,
        name: &str,
        subscribers: &[String],
    ) -> Result<ConversationDetail, ClientApiError> {
        self.create_channel(name, subscribers)
    }

    fn subscribe_channel(&self, owner: &str, channel: &str) -> Result<(), ClientApiError> {
        self.subscribe_channel(owner, channel)
    }

    fn add_contact(&self, mode: ExchangeMode, value: &str) -> Result<ContactView, ClientApiError> {
        // 二维码与短码给节点的是同一段联系人材料；方式只影响界面怎么读它。
        let _ = mode;
        self.store_contact(value)
    }

    fn contact_card(&self) -> Result<String, ClientApiError> {
        self.card()
    }

    fn coin_balance(&self) -> Result<CoinBalance, ClientApiError> {
        self.balance()
    }
}
