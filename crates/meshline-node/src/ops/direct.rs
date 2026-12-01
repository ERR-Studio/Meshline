// SPDX-License-Identifier: GPL-3.0-or-later
//! 一对一会话：握手、发消息、取回附件。真 crypto、真存储、真通道。

use std::collections::BTreeMap;

use meshline_core::{IdentityId, MessageId};
use meshline_crypto::SessionHello;
use meshline_crypto::session::PeerTrust;
use meshline_message::{Conversation, DirectChat, MessageState, ReceivedMessage};

use crate::conversation::ConversationRef;
use crate::error::NodeError;
use crate::node::{Node, message_id, now_ms};
use crate::wire::{MessagePort, NodeFrame};

impl Node {
    /// 与一个联系人建立一对一会话。
    ///
    /// 顺序：先把本端预共享包推过去（对端之后也能主动发），再要对方的那一份；拿到后按联系人
    /// 邀请与设备登记簿验签，建立会话并发出一条 hello。
    ///
    /// # Errors
    ///
    /// 联系人不在簿里、对端在预算内没有应答、预共享包验签失败或通道发送失败时返回错误。
    pub async fn open_direct(&self, peer: IdentityId) -> Result<(), NodeError> {
        let contact = self.contact_or_err(peer).await?;
        // 这一次是新的握手：上一次的「已就绪」不能替它回答，否则发起方会立刻返回并把新会话的
        // 第一条消息送在一个还没装好钥匙的对端上。
        self.ready.lock().await.retain(|ready| *ready != peer);
        self.send_frame(contact.node, NodeFrame::Prekey(self.prekey_bytes()?))
            .await?;
        self.send_frame(contact.node, NodeFrame::PrekeyRequest)
            .await?;
        let bundle = self.wait_bundle(peer).await?;
        let trust = PeerTrust::new(&contact.offer, &contact.registry, now_ms());
        let (session, hello) = SessionHello::initiate(
            self.keystore.identity().public(),
            self.keystore.device(),
            &bundle,
            &trust,
            now_ms(),
        )?;
        let secret = session.sealing_secret();
        self.remember_seal(peer, session.sealing_secret()).await;
        let conversation = Conversation::direct(self.identity(), peer);
        let publisher = conversation.publisher(self.identity())?;
        let chat = DirectChat::new(conversation, publisher, peer, bundle.device().id(), session)?;
        self.chats.lock().await.insert(peer, chat);
        {
            let mut service = self.message.lock().await;
            service.trust_device(
                *contact.offer.identity(),
                bundle.device().clone(),
                contact.registry.clone(),
            );
            service.install_seal_secret(bundle.device().id(), secret);
        }
        self.send_frame(contact.node, NodeFrame::Hello(hello.to_bytes()?))
            .await?;
        self.wait_ready(peer).await
    }

    /// 给一个联系人发一条私聊，附件可选。返回消息编号。
    ///
    /// # Errors
    ///
    /// 还没有会话、封装失败、账本拒绝、附件超出封装桶或通道发送失败时返回错误。
    pub async fn send_direct(
        &self,
        peer: IdentityId,
        body: &[u8],
        attachment: Option<&[u8]>,
    ) -> Result<MessageId, NodeError> {
        let contact = self.contact_or_err(peer).await?;
        let mut chat = self
            .chats
            .lock()
            .await
            .remove(&peer)
            .ok_or(NodeError::NoSession {
                peer: peer.to_string(),
            })?;
        let address = BTreeMap::from([(chat.peer_device(), contact.node)]);
        let id = message_id()?;
        let now = now_ms();
        // 无论发送链在哪一步失败，会话句柄都要放回去：一次被拒的发送不该让这个对端从此「没有会话」。
        let outcome: Result<(), NodeError> = async {
            let mut service = self.message.lock().await;
            service.send(&mut chat, id, body, attachment, now)?;
            service.commit(&id)?;
            service
                .dispatch(&id, &MessagePort::new(self.channel.as_ref()), &address)
                .await?;
            Ok(())
        }
        .await;
        if outcome.is_ok() {
            // 历史只记已经真的走出去的消息：被拒绝的发送不留痕迹，重试不会在历史里出现两条。
            let conversation = ConversationRef::Direct(peer);
            self.remember_sent(id, conversation);
            self.record_outbound(id, conversation, body);
        }
        self.chats.lock().await.insert(peer, chat);
        outcome.map(|()| id)
    }

    /// 一条已发消息的当前状态（三态之一）。
    ///
    /// # Errors
    ///
    /// 本端没有发出过这条消息时返回错误。
    pub async fn message_state(&self, id: &MessageId) -> Result<MessageState, NodeError> {
        Ok(self.message.lock().await.state(id)?)
    }

    /// 本端收到的一条消息，以及它的附件引用。
    ///
    /// # Errors
    ///
    /// 本端没有收到过这条消息时返回 `Ok(None)`。
    pub async fn received_message(&self, id: &MessageId) -> Option<ReceivedMessage> {
        self.message.lock().await.received(id).cloned()
    }
}
