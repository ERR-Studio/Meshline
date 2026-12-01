//! 写路径：发消息、加联系人、读余额（余额仍是替身）。
//!
//! 发送是「握手 → 封好 → 交出去 → 问状态」，每一步都由节点自己做，外壳只把材料接对。任何一步失败
//! 都原样上报：没有「发送看起来成功了，其实没出去」这种状态。

use super::balance::IncentiveClientStandIn;
use super::{NodeClientApi, error, view};
use crate::client::errors::ClientApiError;
use crate::client::types::{CoinBalance, ContactView, MessageView};

/// 等上一次发送被确认的窗口。
///
/// 这个数字是一笔取舍：太短会把「确认慢」（经中继、NAT 打洞后期）误判成「对端重启了」，重新握手
/// 之后那条迟到的确认就再也解不开（接收端每台设备只留一条会话）；太长会让对端真重启之后的恢复
/// 变得迟钝。两秒是「正常的确认几乎一定在之内、而用户已经觉得没发出去」的折中。
const CONFIRM_BUDGET: std::time::Duration = std::time::Duration::from_secs(2);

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
            // 同一对端的握手 + 发送排队走：两条消息同时重握手会让接收端只留最后一条会话，而帧之间
            // 的到达顺序不受保证。
            let lock = self.host.sessions().lock_for(peer);
            let _guard = lock.lock().await;
            self.session_for(&node, peer).await?;
            self.host.sessions().note_sent(peer);
            let id = node
                .send_direct(peer, body.as_bytes(), None)
                .await
                .map_err(|error| error::node_failure("sendMessage", &error))?;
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
            // 确认可能比这条记录先到：那时它没找到会话，只能先收着。
            if self.host.sessions().take_confirmation(&id) {
                self.host.sessions().note_confirmed(peer);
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

    /// 发送之前确认会话还活着。
    ///
    /// 不无条件重握手：每次重握手都会让接收端换掉当前会话，而帧的到达顺序不受保证——上一条消息
    /// 可能还没被解开，新的 Hello 已经替换了它的钥匙。所以先等上一次发送被确认；确认不了（对端
    /// 重启过，它的会话在内存里没了）才重新握手。
    async fn session_for(
        &self,
        node: &meshline_node::Node,
        peer: meshline_core::IdentityId,
    ) -> Result<(), ClientApiError> {
        let sessions = self.host.sessions();
        if !sessions.needs_handshake(peer) {
            return Ok(());
        }
        // 上一条还没被确认时，先给它一个确认的窗口：同一会话下连发不该变成连着手。
        sessions.wait_confirmed(peer, CONFIRM_BUDGET).await;
        if !sessions.needs_handshake(peer) {
            return Ok(());
        }
        node.open_direct(peer)
            .await
            .map_err(|error| error::node_failure("sendMessage", &error))?;
        sessions.mark_handshaked(peer);
        Ok(())
    }

    /// Coin 余额：节点在跑，但这条路上仍然只有替身。
    pub(super) fn balance(&self) -> Result<CoinBalance, ClientApiError> {
        self.host.node_for("coinBalance")?;
        IncentiveClientStandIn.balance()
    }
}
