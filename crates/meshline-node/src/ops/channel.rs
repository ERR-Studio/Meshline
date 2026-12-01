//! Channel：所有者建频道、分发密钥、发布；订阅者的订阅与收信封见 `ops::subscribe`。
//!
//! 这里只有所有者侧的事：建频道时把分发信封逐个送到订阅者，发布时只借用频道对象。

use std::collections::BTreeMap;

use meshline_core::{IdentityId, MessageId, NodeId};
use meshline_crypto::{Channel as PublisherChannel, ChannelGrant, ChannelId};
use meshline_message::{ChannelOutlet, Conversation};

use crate::conversation::ConversationRef;
use crate::error::NodeError;
use crate::hex;
use crate::node::channels::SubscribedChannel;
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
                name: name.to_owned(),
            },
        );
        // 记下「本端有这个频道」：重启之后钥匙没有了，但频道与它名下的历史还得在列表里。
        let record = crate::node::channel_store::ChannelRecord {
            owner: owner.id(),
            name: Some(name.to_owned()),
            role: crate::node::channel_store::ChannelRole::Owner,
        };
        crate::node::channel_store::save(&self.channels_dir, id, &record)?;
        self.channel_records.lock().await.insert(id, record);
        Ok(id)
    }

    /// 以所有者身份在一个频道上发布一条消息。
    ///
    /// 发布只借用频道对象：每一条发布都由发布权柄现铸一张一次性凭证，所以同一个频道可以反复发布。
    /// 频道簿的锁覆盖整次发布，因为发布序号与状态机的提交必须按同一次发布的顺序落到盘上。
    ///
    /// # Errors
    ///
    /// 频道不在本端手里、或发送链上任何一步失败时返回错误。
    pub async fn publish(&self, channel: ChannelId, body: &[u8]) -> Result<MessageId, NodeError> {
        let channels = self.channels.lock().await;
        let Some(held) = channels.get(&channel) else {
            // 本端以前建过它、只是这次进程里没有钥匙：说清楚。订阅者（本端从来不是所有者）或者
            // 完全没见过的频道，仍然是「本端没有这个频道」。
            let owned_before =
                self.channel_records
                    .lock()
                    .await
                    .get(&channel)
                    .is_some_and(|record| {
                        record.role == crate::node::channel_store::ChannelRole::Owner
                    });
            return Err(if owned_before {
                NodeError::ChannelLocked {
                    channel: hex::encode(channel.as_bytes()),
                }
            } else {
                NodeError::UnknownChannel {
                    channel: hex::encode(channel.as_bytes()),
                }
            });
        };
        let owner = self.keystore.identity();
        let publisher = held.conversation.publisher(owner.id())?;
        let subscribers: Vec<IdentityId> = held.conversation.subscribers().copied().collect();
        let mut outlet = ChannelOutlet::new(
            held.conversation.clone(),
            publisher,
            &held.channel,
            owner,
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
        let conversation = ConversationRef::Channel(channel);
        self.remember_sent(id, conversation);
        self.record_outbound(id, conversation, body);
        Ok(id)
    }
    /// 本端订阅成功的频道。
    #[must_use]
    pub async fn subscriptions(&self) -> Vec<ChannelId> {
        self.subscriptions.lock().await.keys().copied().collect()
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
        // 分发信封可能因为传输层重发而到两次：同一个频道已经装好了就不再装一遍。
        if self
            .subscriptions
            .lock()
            .await
            .contains_key(&grant.channel())
        {
            return Ok(());
        }
        let mut service = self.message.lock().await;
        service.install_channel_grant(&owner, &grant)?;
        drop(service);
        let record = crate::node::channel_store::ChannelRecord {
            owner: owner.id(),
            name: None,
            role: crate::node::channel_store::ChannelRole::Subscriber,
        };
        crate::node::channel_store::save(&self.channels_dir, grant.channel(), &record)?;
        self.channel_records
            .lock()
            .await
            .insert(grant.channel(), record);
        self.subscriptions.lock().await.insert(
            grant.channel(),
            SubscribedChannel {
                owner: owner.id(),
                name: None,
            },
        );
        Ok(())
    }
}
