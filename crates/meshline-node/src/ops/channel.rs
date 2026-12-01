//! Channel：所有者建频道、分发密钥、发布；订阅者只收。

use std::collections::BTreeMap;

use meshline_core::{IdentityId, MessageId, NodeId};
use meshline_crypto::{Channel as PublisherChannel, ChannelGrant, ChannelId};
use meshline_message::{ChannelOutlet, Conversation};

use crate::error::NodeError;
use crate::hex;
use crate::node::{HeldChannel, Node, message_id, now_ms};
use crate::wire::{MessagePort, NodeFrame};

impl Node {
    /// 建一个频道，并把频道密钥的分发信封逐个发给订阅者。
    ///
    /// 分发信封本身已经是封给订阅者设备的密文，因此它直接走通道。
    ///
    /// # Errors
    ///
    /// 订阅者不在联系人簿里、或还没与它建立会话（拿不到它的设备公钥）时返回错误。
    pub async fn create_channel(
        &self,
        name: &str,
        subscribers: Vec<IdentityId>,
    ) -> Result<ChannelId, NodeError> {
        let owner = self.keystore.identity();
        let channel = PublisherChannel::create(owner.public(), name)?;
        let conversation = Conversation::channel(owner.id(), subscribers.iter().copied());
        for subscriber in &subscribers {
            let contact = self.contact_or_err(*subscriber).await?;
            let bundle =
                self.bundles
                    .lock()
                    .await
                    .get(subscriber)
                    .cloned()
                    .ok_or(NodeError::NoSession {
                        peer: subscriber.to_string(),
                    })?;
            let grant = channel.grant(owner, self.keystore.device(), bundle.device())?;
            self.send_frame(contact.node, NodeFrame::Grant(grant.to_bytes()?))
                .await?;
        }
        let id = channel.id();
        self.channels.lock().await.insert(
            id,
            HeldChannel {
                channel,
                conversation,
            },
        );
        Ok(id)
    }

    /// 以所有者身份在一个频道上发布一条消息。
    ///
    /// **当前限制**：`meshline_crypto::Channel` 不实现 `Clone`，`ChannelOutlet` 也只按值收下
    /// 它、不还回来，所以一个频道对象在一次发布之后就不能再用。多发布几次需要 crypto 侧给出
    /// `Channel: Clone` 或一个取回句柄的方法（已写进线程报告）。这里不做任何假装：第二个发布
    /// 会报「本端没有这个频道」。
    ///
    /// # Errors
    ///
    /// 频道不在本端手里、或发送链上任何一步失败时返回错误。
    pub async fn publish(&self, channel: ChannelId, body: &[u8]) -> Result<MessageId, NodeError> {
        let held = self.channels.lock().await.remove(&channel).ok_or_else(|| {
            NodeError::UnknownChannel {
                channel: hex::encode(channel.as_bytes()),
            }
        })?;
        let owner = self.identity();
        let publisher = held.conversation.publisher(owner)?;
        let subscribers: Vec<IdentityId> = held.conversation.subscribers().copied().collect();
        let mut outlet = ChannelOutlet::new(
            held.conversation,
            publisher,
            held.channel,
            self.keystore.identity(),
            subscribers,
        )?;
        let id = message_id()?;
        let mut service = self.message.lock().await;
        service.send(&mut outlet, id, body, None, now_ms())?;
        service.commit(&id)?;
        drop(service);
        let peers: Vec<(meshline_core::DeviceId, NodeId)> = self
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
        let addresses: BTreeMap<meshline_core::DeviceId, NodeId> = peers.into_iter().collect();
        self.message
            .lock()
            .await
            .dispatch(&id, &MessagePort::new(self.channel.as_ref()), &addresses)
            .await?;
        Ok(id)
    }

    /// 本端订阅成功的频道。
    #[must_use]
    pub async fn subscriptions(&self) -> Vec<ChannelId> {
        self.subscriptions.lock().await.clone()
    }

    /// 收下一份频道分发信封。发件人必须是这个频道的所有者。
    pub(crate) async fn install_grant(&self, from: NodeId, bytes: &[u8]) -> Result<(), NodeError> {
        let grant = ChannelGrant::from_bytes(bytes)?;
        let owner = self
            .contacts
            .lock()
            .await
            .contacts()
            .iter()
            .find(|contact| contact.node == from)
            .map(|contact| *contact.offer.identity())
            .ok_or_else(|| NodeError::UnknownContact {
                identity: from.to_string(),
            })?;
        let mut service = self.message.lock().await;
        service.install_channel_grant(&owner, &grant)?;
        drop(service);
        self.subscriptions.lock().await.push(grant.channel());
        Ok(())
    }
}
