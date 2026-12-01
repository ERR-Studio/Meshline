// SPDX-License-Identifier: GPL-3.0-or-later
//! 群消息：按权限矩阵发布，逐设备封好送出去；以及把本端的发送链起点交给成员。

use std::collections::BTreeMap;

use meshline_core::{IdentityId, MessageId};
use meshline_crypto::{GroupId, IdentityPublic};
use meshline_message::GroupOutlet;

use crate::conversation::ConversationRef;
use crate::error::NodeError;
use crate::hex;
use crate::node::{Node, message_id, now_ms};
use crate::wire::{MessagePort, NodeFrame};

impl Node {
    /// 在群里发一条消息。
    ///
    /// 发布权来自权限矩阵：被移除的成员拿不到发布凭证，这一步在加密之前就失败，不会白白用掉一次
    /// 链序号，也不会把消息写给任何设备。
    ///
    /// # Errors
    ///
    /// 群不在本端、本端没有发布权（已被移除或不是成员）、没有可送达的成员设备、或发送链上任何一步
    /// 失败时返回错误。
    pub async fn send_group(&self, id: GroupId, body: &[u8]) -> Result<MessageId, NodeError> {
        let id_of_message = message_id()?;
        let (conversation, publisher, recipients, key) = {
            let mut groups = self.groups.lock().await;
            let held = groups.get_mut(&id).ok_or_else(|| NodeError::UnknownGroup {
                group: hex::encode(id.as_bytes()),
            })?;
            let me = self.keystore.identity();
            let publisher = held.group.conversation().publisher(me.id())?;
            let recipients: Vec<IdentityId> = held
                .group
                .conversation()
                .members()
                .copied()
                .filter(|member| *member != me.id())
                .collect();
            let key = held.key.take().ok_or(NodeError::Malformed {
                what: "this group has no sending chain",
            })?;
            (
                held.group.conversation().clone(),
                publisher,
                recipients,
                key,
            )
        };
        let mut outlet = GroupOutlet::new(conversation, publisher, key, recipients)?;
        let mut service = self.message.lock().await;
        let sent = service.send(&mut outlet, id_of_message, body, None, now_ms());
        // 无论这一步成没成，发送链都要放回去：一次被拒的发送不该让这个群从此发不出任何消息。
        let key = outlet.into_key();
        if let Some(held) = self.groups.lock().await.get_mut(&id) {
            held.key = Some(key);
        }
        // 没发出去就不上链：那会写进一条不存在的消息。
        let state = sent.and_then(|_| service.commit(&id_of_message));
        drop(service);
        state?;
        let addresses: BTreeMap<_, _> = self
            .contacts
            .lock()
            .await
            .contacts()
            .iter()
            .flat_map(|contact| {
                contact
                    .registry
                    .authorized_devices()
                    .map(|device| (*device, contact.node))
            })
            .collect();
        self.message
            .lock()
            .await
            .dispatch(
                &id_of_message,
                &MessagePort::new(self.channel.as_ref()),
                &addresses,
            )
            .await?;
        let conversation = ConversationRef::Group(id);
        self.remember_sent(id_of_message, conversation);
        self.record_outbound(id_of_message, conversation, body);
        Ok(id_of_message)
    }

    /// 把自己在这个群里的发送链起点交给某个成员。
    pub(crate) async fn share_chain(
        &self,
        id: GroupId,
        member: IdentityId,
    ) -> Result<(), NodeError> {
        let bytes = {
            let groups = self.groups.lock().await;
            let held = groups.get(&id).ok_or_else(|| NodeError::UnknownGroup {
                group: hex::encode(id.as_bytes()),
            })?;
            let key = held.key.as_ref().ok_or(NodeError::Malformed {
                what: "this group has no sending chain",
            })?;
            key.distribution(
                self.keystore.identity().public(),
                self.keystore.device(),
                now_ms(),
            )?
            .to_bytes()
        };
        let Ok(contact) = self.contact_or_err(member).await else {
            return Ok(());
        };
        self.send_frame(contact.node, NodeFrame::GroupKey(bytes))
            .await
    }

    /// 一个身份的公钥材料，取自本端联系人簿。
    pub(crate) async fn identity_public_of(
        &self,
        identity: IdentityId,
    ) -> Result<IdentityPublic, NodeError> {
        self.contacts
            .lock()
            .await
            .contacts()
            .iter()
            .find(|contact| contact.identity() == identity)
            .map(|contact| *contact.offer.identity())
            .ok_or_else(|| NodeError::UnknownContact {
                identity: identity.to_string(),
            })
    }
}
