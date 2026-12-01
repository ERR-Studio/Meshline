// SPDX-License-Identifier: GPL-3.0-or-later
//! 订阅：订阅者向所有者要一份分发信封，所有者只发给自己的联系人。
//!
//! 规格把「订阅者如何加入或退出 Channel」列为待决问题（§9#10），本期只做这一条最小路径：
//! 没有中心频道目录，没有服务器替谁持有频道密钥，所有者对每个请求现封一份分发信封，发件人必须
//! 是自己的联系人。请求发出不等于订阅成功——只有分发信封真的解开了，频道才出现在
//! [`crate::Node::subscriptions`] 里。

use meshline_core::{IdentityId, NodeId};
use meshline_crypto::{ChannelGrant, ChannelId};
use meshline_message::Conversation;

use crate::error::NodeError;
use crate::hex;
use crate::node::Node;
use crate::node::channels::SubscribedChannel;
use crate::wire::NodeFrame;

impl Node {
    /// 请所有者把一个频道分发给自己。
    ///
    /// # Errors
    ///
    /// 所有者不是联系人、或通道发不出去时返回错误。
    pub async fn subscribe_channel(
        &self,
        owner: IdentityId,
        channel: ChannelId,
    ) -> Result<(), NodeError> {
        let contact = self.contact_or_err(owner).await?;
        self.send_frame(
            contact.node,
            NodeFrame::Subscribe(channel.as_bytes().to_vec()),
        )
        .await
    }

    /// 收下一条订阅请求：只有持有该频道的一方能发分发信封，而且只发给联系人。
    pub(crate) async fn install_subscribe_request(
        &self,
        from: NodeId,
        bytes: &[u8],
    ) -> Result<(), NodeError> {
        let channel: [u8; 32] = bytes.try_into().map_err(|_| NodeError::Malformed {
            what: "a subscription request is not a 32-byte channel id",
        })?;
        let channel = ChannelId::from_bytes(channel);
        let subscriber = self
            .contacts
            .lock()
            .await
            .identity_of_node(&from)
            .ok_or_else(|| NodeError::UnknownContact {
                identity: from.to_string(),
            })?;
        let contact = self.contact_or_err(subscriber).await?;
        // 分发信封是封给**订阅者设备**的，所以先要有它的设备公钥（预共享包里带着）。
        let bundle =
            self.bundles
                .lock()
                .await
                .get(&subscriber)
                .cloned()
                .ok_or(NodeError::NoSession {
                    peer: subscriber.to_string(),
                })?;
        let grant = {
            let mut channels = self.channels.lock().await;
            let held = channels
                .get_mut(&channel)
                .ok_or_else(|| NodeError::UnknownChannel {
                    channel: hex::encode(channel.as_bytes()),
                })?;
            let grant = held.channel.grant(
                self.keystore.identity(),
                self.keystore.device(),
                bundle.device(),
            )?;
            // 新订阅者加入名单：之后的发布会送到它。
            let mut subscribers: Vec<IdentityId> =
                held.conversation.subscribers().copied().collect();
            if !subscribers.contains(&subscriber) {
                subscribers.push(subscriber);
            }
            held.conversation = Conversation::channel(self.identity(), subscribers);
            grant
        };
        self.send_frame(contact.node, NodeFrame::Grant(grant.to_bytes()?))
            .await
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
        // 盘上的记录是本端见过的**最新**一代：重启之后收件端是空的，一份迟到的旧信封不能被当成
        // 「第一次收到」再装进来——那样记录与订阅会退回上一代，新一代的消息全都解不开，而本端还会
        // 以为自己拿着钥匙。同一代的信封照装：重启丢的是钥匙，不是记忆。
        let floor = self
            .channel_records
            .lock()
            .await
            .get(&grant.channel())
            .map(|record| record.epoch);
        if !carries_current_generation(floor, grant.epoch()) {
            return Ok(());
        }
        // 分发信封因为传输层重发会到两次，但同一个频道也会**换钥匙**：所有者重建一次，标识不变、
        // 纪元前进，订阅者要跟上新的那把。消息层按纪元做出取舍，这里只跟着它的结论走：重发的旧
        // 信封被拒时，记录上的纪元不能倒退。
        let mut service = self.message.lock().await;
        let update = service.install_channel_grant(&owner, &grant)?;
        drop(service);
        if update.kept_previous() {
            return Ok(());
        }
        let record = crate::node::channel_store::ChannelRecord {
            owner: owner.id(),
            name: None,
            role: crate::node::channel_store::ChannelRole::Subscriber,
            epoch: grant.epoch(),
        };
        crate::node::channel_store::save(
            &self.vault,
            &self.channels_dir,
            grant.channel(),
            &record,
        )?;
        self.channel_records
            .lock()
            .await
            .insert(grant.channel(), record);
        self.subscriptions.lock().await.insert(
            grant.channel(),
            SubscribedChannel {
                owner: owner.id(),
                name: None,
                epoch: grant.epoch(),
            },
        );
        Ok(())
    }
}

/// 一份分发信封是否不早于本端记录里的那一代。
///
/// 记录是「见过的最新一代」的下界，而重启会清空收件端里的钥匙：所以同一代要照装（那是把丢失的
/// 钥匙拿回来），更低的一代要拒绝（那是被取代的旧信封，装上去就让记录与订阅一起倒退）。
const fn carries_current_generation(floor: Option<u32>, epoch: u32) -> bool {
    match floor {
        Some(floor) => epoch >= floor,
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grant_below_the_recorded_epoch_is_refused() {
        assert!(!carries_current_generation(Some(2), 1));
        assert!(
            carries_current_generation(Some(2), 2),
            "同一代是把钥匙拿回来"
        );
        assert!(carries_current_generation(Some(2), 3));
        assert!(
            carries_current_generation(None, 0),
            "第一次收到这一代的分发"
        );
    }
}
