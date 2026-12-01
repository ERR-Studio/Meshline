// SPDX-License-Identifier: GPL-3.0-or-later
//! Channel：所有者建频道、分发密钥、发布；订阅者的订阅与收信封见 `ops::subscribe`。
//!
//! 这里只有所有者侧的事：建频道时把分发信封逐个送到订阅者，发布时只借用频道对象。

use std::collections::BTreeMap;

use meshline_core::{IdentityId, MessageId, NodeId};
use meshline_crypto::{Channel as PublisherChannel, ChannelId};
use meshline_message::{ChannelOutlet, Conversation};

use crate::conversation::ConversationRef;
use crate::error::NodeError;
use crate::hex;
use crate::node::{HeldChannel, Node, message_id, now_ms};
use crate::wire::{MessagePort, NodeFrame};

impl Node {
    /// 建一个频道，并把频道密钥的分发信封逐个发给订阅者。
    ///
    /// 标识由（所有者公钥，名字）派生，所以同名再建一次不是新建，而是**重建**同一个频道：纪元
    /// 接着本端记录里的那一代往前推一格，钥匙重新生成。纪元随分发信封走线，订阅者据此分辨新
    /// 一代的分发与重发的旧信封。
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
        let id = ChannelId::derive(owner.public(), name);
        // 分配一代钥匙与把这一代记进盘上**都在分发之前**：发给订阅者的那一代，即使没发全也算用掉了。
        // 否则一次半路失败的重建会再用同一个纪元换一把新钥匙，而拿到上一把的订阅者会把重试的那把
        // 当成「同纪元的另一把」拒绝掉，重订也救不回来——它换回来的还是那把被拒的钥匙。
        //
        // 记录锁覆盖分配：两个并发的同名建频道因此不会拿到同一代。记录里记的就是本端用过的最高
        // 一代（每次分配都同时写记录，而且写在这里），所以只读记录就够，不必再去碰 `channels`。
        let channel = {
            let mut records = self.channel_records.lock().await;
            let channel = match records.get(&id).map(|record| record.epoch) {
                Some(epoch) => PublisherChannel::recreate(owner.public(), name, epoch)?,
                None => PublisherChannel::create(owner.public(), name)?,
            };
            let record = crate::node::channel_store::ChannelRecord {
                owner: owner.id(),
                name: Some(name.to_owned()),
                role: crate::node::channel_store::ChannelRole::Owner,
                epoch: channel.epoch(),
            };
            crate::node::channel_store::save(&self.vault, &self.channels_dir, id, &record)?;
            records.insert(id, record);
            channel
        };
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
        // 插进来的一代不能比手里的一代旧：两个同名的建频道可以并行（分配是串行的，插入不是），
        // 先分配的那次可能后插入。让它盖掉新一代，本端就会在旧纪元上发布，而订阅者已经停在新一代。
        let mut channels = self.channels.lock().await;
        let stale = channels
            .get(&id)
            .is_some_and(|held| held.channel.epoch() > channel.epoch());
        if !stale {
            channels.insert(
                id,
                HeldChannel {
                    channel,
                    conversation,
                    name: name.to_owned(),
                },
            );
        }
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
}
