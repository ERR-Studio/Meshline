//! 写路径：发消息、加联系人、读余额（余额仍是替身）。
//!
//! 发送是「握手 → 封好 → 交出去 → 问状态」，每一步都由节点自己做，外壳只把材料接对。任何一步失败
//! 都原样上报：没有「发送看起来成功了，其实没出去」这种状态。

use meshline_node::NodeError;

use super::balance::IncentiveClientStandIn;
use super::{NodeClientApi, error, view};
use crate::client::errors::ClientApiError;
use crate::client::types::{CoinBalance, ContactView, MessageView};

impl NodeClientApi {
    /// 发一条消息：握手、发送、问状态，一步都不跳过。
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
        let peer = view::peer(conversation_id)?;
        self.host.run(async {
            let node = self.host.ensure_node().await?;
            self.open_if_needed(&node, peer).await?;
            let id = match node.send_direct(peer, body.as_bytes(), None).await {
                Ok(id) => id,
                // 会话可能在对端重启后失效：重新握手一次再发，仍然失败就如实报错。
                Err(NodeError::NoSession { .. }) => {
                    self.host.clear_session(peer);
                    self.open_if_needed(&node, peer).await?;
                    node.send_direct(peer, body.as_bytes(), None)
                        .await
                        .map_err(|error| error::node_failure("sendMessage", &error))?
                }
                Err(error) => return Err(error::node_failure("sendMessage", &error)),
            };
            let state = node
                .message_state(&id)
                .await
                .map_err(|error| error::node_failure("sendMessage", &error))?;
            let message = MessageView {
                id: id.to_string(),
                conversation_id: conversation_id.to_owned(),
                sender_label: "我".to_owned(),
                sent_at_ms: meshline_node::node::now_ms(),
                state: view::state(state),
                from_self: true,
                body: body.to_owned(),
            };
            if let Ok(mut transcript) = self.host.transcript().lock() {
                transcript.record(message.clone(), Some(id));
            }
            Ok(message)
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

    /// 需要时握一次手。握手本身失败就报错，仍然不假装发出去过。
    async fn open_if_needed(
        &self,
        node: &meshline_node::Node,
        peer: meshline_core::IdentityId,
    ) -> Result<(), ClientApiError> {
        if self.host.has_session(peer) {
            return Ok(());
        }
        node.open_direct(peer)
            .await
            .map_err(|error| error::node_failure("sendMessage", &error))?;
        self.host.mark_session(peer);
        Ok(())
    }
}
