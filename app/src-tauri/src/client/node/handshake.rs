// SPDX-License-Identifier: GPL-3.0-or-later
//! 发送前的握手：什么时候重新握手、发送句柄怎么拿、以及群组与频道发送前把会话准备好。
//!
//! 判断只有两条——本端是否与它对过手，以及**上一次发送是否收到了确认**。没有确认就是重新握手的
//! 理由；有确认就不能重握手，因为接收端每台设备只留一条会话，而帧的到达顺序不受保证。

use std::sync::Arc;

use meshline_core::MessageId;
use meshline_node::Node;

use super::{NodeClientApi, error};
use crate::client::errors::ClientApiError;

/// 等上一次发送被确认的窗口。
///
/// 这个数字是一笔取舍：太短会把「确认慢」（经中继、NAT 打洞后期）误判成「对端重启了」，重新握手
/// 之后那条迟到的确认就再也解不开（接收端每台设备只留一条会话）；太长会让对端真重启之后的恢复
/// 变得迟钝。两秒是「正常的确认几乎一定在之内、而用户已经觉得没发出去」的折中。
const CONFIRM_BUDGET: std::time::Duration = std::time::Duration::from_secs(2);

impl NodeClientApi {
    /// 与这些身份逐个确认会话（需要时才握手）。群消息与频道发布都要逐设备封，没有会话就发不出去。
    pub(super) async fn ensure_sessions(
        &self,
        node: &Arc<Node>,
        peers: Vec<meshline_core::IdentityId>,
    ) -> Result<(), ClientApiError> {
        for peer in peers {
            if peer == node.identity() {
                continue;
            }
            let lock = self.host.sessions().lock_for(peer);
            let _guard = lock.lock().await;
            self.session_for(node, peer).await?;
        }
        Ok(())
    }

    /// 一条私聊：握手、发送、问状态，一步都不跳过。
    pub(super) async fn send_direct(
        &self,
        node: &Arc<Node>,
        peer: meshline_core::IdentityId,
        body: &str,
    ) -> Result<MessageId, ClientApiError> {
        // 同一对端的握手 + 发送排队走：两条消息同时重握手会让接收端只留最后一条会话，而帧之间
        // 的到达顺序不受保证。
        let lock = self.host.sessions().lock_for(peer);
        let _guard = lock.lock().await;
        self.session_for(node, peer).await?;
        self.host.sessions().note_sent(peer);
        let id = node
            .send_direct(peer, body.as_bytes(), None)
            .await
            .map_err(|error| error::node_failure("sendMessage", &error))?;
        // 确认可能比这条记录先到：那时它没找到会话，只能先收着。
        if self.host.sessions().take_confirmation(&id) {
            self.host.sessions().note_confirmed(peer);
        }
        Ok(id)
    }

    /// 发送之前确认会话还活着。
    ///
    /// 不无条件重握手：每次重握手都会让接收端换掉当前会话，而帧的到达顺序不受保证——上一条消息
    /// 可能还没被解开，新的 Hello 已经替换了它的钥匙。所以先等上一次发送被确认；确认不了（对端
    /// 重启过，它的会话在内存里没了）才重新握手。
    async fn session_for(
        &self,
        node: &Arc<Node>,
        peer: meshline_core::IdentityId,
    ) -> Result<(), ClientApiError> {
        if peer == node.identity() {
            return Ok(());
        }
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
}
