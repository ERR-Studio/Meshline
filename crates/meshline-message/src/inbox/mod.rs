//! 接收端状态：已收消息，以及三种会话各自的解密材料。
//!
//! 解密材料都按「哪一对设备、哪一个会话」索引：直聊会话按对端设备记，群钥链按「群标识 +
//! 发送设备」记。同一个发送设备可能同时在两个群里各有一条链，两个频道也可能由同一个所有者
//! 发出，因此只按发送设备索引会让它们互相覆盖。

use std::collections::BTreeMap;

use meshline_core::{DeviceId, MessageId};
use meshline_crypto::{ChannelId, ChannelKey, GroupId, ReceivingChain, Session};

mod received;

pub use received::ReceivedMessage;

/// 接收端状态。
#[derive(Default)]
pub(crate) struct Inbox {
    received: BTreeMap<MessageId, ReceivedMessage>,
    sessions: BTreeMap<DeviceId, Session>,
    chains: BTreeMap<(GroupId, DeviceId), ReceivingChain>,
    channels: BTreeMap<ChannelId, ChannelKey>,
    channel_epochs: BTreeMap<ChannelId, u32>,
}

impl Inbox {
    /// 登记与某台对端设备的直聊会话。
    pub(crate) fn install_session(&mut self, peer_device: DeviceId, session: Session) {
        self.sessions.insert(peer_device, session);
    }

    /// 登记或推进某台发送设备在某个群里的发送链。
    ///
    /// 记录可以重放、可以被转发，所以这里拒绝任何不前进的记录：纪元更低，或者纪元相同但序号
    /// 退后。只比较纪元会漏掉「同纪元旧记录」这一种，那同样会把接收端回滚到已经丢弃的钥匙上。
    pub(crate) fn install_chain(
        &mut self,
        sender: &meshline_crypto::DeviceDescriptor,
        distribution: &meshline_crypto::SenderKeyDistribution,
        group: GroupId,
    ) -> Result<(), meshline_crypto::CryptoError> {
        let key = (group, sender.id());
        match self.chains.get_mut(&key) {
            Some(existing) => {
                let stale = distribution.epoch() < existing.epoch()
                    || (distribution.epoch() == existing.epoch()
                        && distribution.index() < existing.next_index());
                if stale {
                    return Err(meshline_crypto::CryptoError::StaleDistribution {
                        cached: existing.epoch(),
                        got: distribution.epoch(),
                    });
                }
                existing.accept_next(distribution, sender, group)
            }
            None => {
                let chain = ReceivingChain::accept(distribution, sender, group)?;
                self.chains.insert(key, chain);
                Ok(())
            }
        }
    }

    /// 登记频道密钥。
    pub(crate) fn install_channel_key(&mut self, channel: ChannelId, key: ChannelKey, epoch: u32) {
        self.channels.insert(channel, key);
        self.channel_epochs.insert(channel, epoch);
    }

    pub(crate) fn session_mut(&mut self, peer_device: &DeviceId) -> Option<&mut Session> {
        self.sessions.get_mut(peer_device)
    }

    pub(crate) fn chain_mut(
        &mut self,
        group: GroupId,
        sender: &DeviceId,
    ) -> Option<&mut ReceivingChain> {
        self.chains.get_mut(&(group, *sender))
    }

    pub(crate) fn channel_key(&self, channel: &ChannelId) -> Option<(&ChannelKey, u32)> {
        let key = self.channels.get(channel)?;
        let epoch = *self.channel_epochs.get(channel)?;
        Some((key, epoch))
    }

    /// 已完成受理的消息。
    pub(crate) fn received(&self, id: &MessageId) -> Option<&ReceivedMessage> {
        self.received.get(id)
    }

    /// 隐藏一条已受理的消息（软删除只改本端可见性）。
    pub(crate) fn hide(&mut self, id: &MessageId) {
        if let Some(message) = self.received.get_mut(id) {
            message.hide();
        }
    }

    /// 存一条已受理的消息。
    pub(crate) fn store(&mut self, message: ReceivedMessage) {
        self.received.insert(message.id(), message);
    }
}
