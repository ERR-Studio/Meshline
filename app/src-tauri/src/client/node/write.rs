// SPDX-License-Identifier: GPL-3.0-or-later
//! 写路径：发消息。私聊走握手 + 发送，群组走群主的会话密钥，Channel 只有所有者能发布。
//!
//! 每一步都由节点自己做，外壳只把材料接对。任何一步失败都原样上报：没有「发送看起来成功了，
//! 其实没出去」这种状态。

use meshline_core::MessageId;
use meshline_node::conversation::ConversationRef;

use super::balance::IncentiveClientStandIn;
use super::view::{self, Labels};
use super::{NodeClientApi, error, traffic};
use crate::client::errors::ClientApiError;
use crate::client::types::{CoinBalance, ContactView, MessageView};

impl NodeClientApi {
    /// 发一条消息。私聊与群组走这里；Channel 没有订阅者的发送路径（C-CONV-3）。
    pub(super) fn deliver(
        &self,
        conversation_id: &str,
        body: &str,
    ) -> Result<MessageView, ClientApiError> {
        if body.trim().is_empty() {
            return Err(ClientApiError::invalid_request(
                "sendMessage",
                "正文是空的：空消息不发送".to_owned(),
            ));
        }
        let conversation = traffic::conversation_ref(conversation_id)?;
        if conversation.kind() == meshline_message::ConversationKind::Channel {
            return Err(ClientApiError::invalid_request(
                "sendMessage",
                "Channel 只有所有者能发布：这里不是发送入口".to_owned(),
            ));
        }
        let id = self.host.run(async {
            let node = self.host.ensure_node().await?;
            let id = match conversation {
                ConversationRef::Direct(peer) => self.send_direct(&node, peer, body).await?,
                ConversationRef::Group(group) => {
                    // 群消息逐设备封：没有会话的成员设备收不到，所以先握手再发。
                    let members = node
                        .group(group)
                        .await
                        .map(|view| view.members)
                        .unwrap_or_default();
                    self.ensure_sessions(&node, members).await?;
                    node.send_group(group, body.as_bytes())
                        .await
                        .map_err(|error| error::node_failure("sendMessage", &error))?
                }
                ConversationRef::Channel(_) => {
                    return Err(ClientApiError::invalid_request(
                        "sendMessage",
                        "Channel 只有所有者能发布".to_owned(),
                    ));
                }
            };
            Ok(id)
        })?;
        self.reply(conversation_id, conversation, id)
    }

    /// 以所有者身份在一个 Channel 上发布。
    pub(super) fn publish(
        &self,
        conversation_id: &str,
        body: &str,
    ) -> Result<MessageView, ClientApiError> {
        if body.trim().is_empty() {
            return Err(ClientApiError::invalid_request(
                "publish",
                "正文是空的：空发布不发出去".to_owned(),
            ));
        }
        let conversation = traffic::conversation_ref(conversation_id)?;
        let ConversationRef::Channel(channel) = conversation else {
            return Err(ClientApiError::invalid_request(
                "publish",
                "只有 Channel 有发布路径".to_owned(),
            ));
        };
        let id = self.host.run(async {
            let node = self.host.ensure_node().await?;
            // 频道消息同样逐设备封：先与订阅者建立会话，再发布。
            let subscribers = node
                .channel_view(channel)
                .await
                .and_then(|view| view.subscribers)
                .unwrap_or_default();
            self.ensure_sessions(&node, subscribers).await?;
            node.publish(channel, body.as_bytes())
                .await
                .map_err(|error| error::node_failure("publish", &error))
        })?;
        self.reply(conversation_id, conversation, id)
    }

    /// 发出去的消息 → 界面上的气泡。读的是节点刚写进历史的那条记录，不是这里另造的形状。
    fn reply(
        &self,
        conversation_id: &str,
        conversation: ConversationRef,
        id: MessageId,
    ) -> Result<MessageView, ClientApiError> {
        let labels = Labels::of(&self.host.contacts("sendMessage")?);
        self.host.run(async {
            let node = self.host.ensure_node().await?;
            let entry = node
                .history_entry(conversation, id)
                .await
                .map_err(|error| error::node_failure("sendMessage", &error))?
                .ok_or_else(|| {
                    ClientApiError::internal(
                        "sendMessage",
                        "消息已经发出，但历史里读不到它".to_owned(),
                    )
                })?;
            Ok(view::entry(&entry, conversation_id, &labels))
        })
    }

    /// 存下一段换来的联系人材料。
    pub(super) fn store_contact(&self, value: &str) -> Result<ContactView, ClientApiError> {
        self.host.run(async {
            let node = self.host.ensure_node().await?;
            let identity = node
                .add_contact(value)
                .await
                .map_err(|error| error::node_failure("addContact", &error))?;
            let contacts = self.host.contacts("addContact")?;
            contacts
                .iter()
                .find(|contact| contact.identity() == identity)
                .map(view::contact)
                .ok_or_else(|| {
                    ClientApiError::internal(
                        "addContact",
                        "联系人已经保存，但联系人簿里读不到它".to_owned(),
                    )
                })
        })
    }

    /// Coin 余额：节点在跑，但这条路上仍然只有替身。
    pub(super) fn balance(&self) -> Result<CoinBalance, ClientApiError> {
        self.host.node_for("coinBalance")?;
        IncentiveClientStandIn.balance()
    }
}
