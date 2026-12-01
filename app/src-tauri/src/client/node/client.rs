//! [`ClientApi`] 的唯一实现：每个方法只做一次转发，判断都在 [`super::read`] 与 [`super::write`]。
//!
//! 这一层薄是刻意的：接缝的形状与 UI 一一对应，多一行判断就会在下一条后端上重复一遍。

use super::NodeClientApi;
use crate::client::api::ClientApi;
use crate::client::errors::ClientApiError;
use crate::client::types::{
    CoinBalance, ContactView, ConversationView, ExchangeMode, MessageView, Startup,
};

impl ClientApi for NodeClientApi {
    fn startup(&self) -> Result<Startup, ClientApiError> {
        self.snapshot()
    }

    fn conversations(&self) -> Result<Vec<ConversationView>, ClientApiError> {
        self.conversation_views()
    }

    fn messages(&self, conversation_id: &str) -> Result<Vec<MessageView>, ClientApiError> {
        self.transcript_of(conversation_id)
    }

    fn send_message(
        &self,
        conversation_id: &str,
        body: &str,
    ) -> Result<MessageView, ClientApiError> {
        self.deliver(conversation_id, body)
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
