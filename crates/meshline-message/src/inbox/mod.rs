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

/// 一台对端设备的直聊会话：当前的一条，以及被它替换掉的那一条。
///
/// **一次握手不该让已经在路上的字节变得解不开。** 传输层一帧一条流，到达顺序不受保证：新的
/// 会话装好时，上一条会话封好的正文可能才刚到。留一代退路是对这件事的承担，不是缓存优化——不要
/// 把它「简化」回一条。被替换的那一条只在当前这条解不开时试，并且只有解开它才会推进它的计数。
struct SessionSlots {
    current: Session,
    previous: Option<Session>,
}

/// 接收端状态。
#[derive(Default)]
pub(crate) struct Inbox {
    received: BTreeMap<MessageId, ReceivedMessage>,
    sessions: BTreeMap<DeviceId, SessionSlots>,
    chains: BTreeMap<(GroupId, DeviceId), ReceivingChain>,
    channels: BTreeMap<ChannelId, ChannelKey>,
    channel_epochs: BTreeMap<ChannelId, u32>,
}

impl Inbox {
    /// 登记与某台对端设备的直聊会话。
    pub(crate) fn install_session(&mut self, peer_device: DeviceId, session: Session) {
        match self.sessions.get_mut(&peer_device) {
            Some(slots) => slots.previous = Some(std::mem::replace(&mut slots.current, session)),
            None => {
                self.sessions.insert(
                    peer_device,
                    SessionSlots {
                        current: session,
                        previous: None,
                    },
                );
            }
        }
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
    ///
    /// 只忽略**更旧**的纪元，同纪元照装。
    ///
    /// 更低的纪元是「重发的旧信封后到」，装上去会让之后在新钥匙下封出来的消息全都解不开。同一个
    /// 纪元则不能当重复丢掉：`Channel::create` 的纪元目前恒为 0，所有者用同一个名字重建频道时标识
    /// 不变、纪元也不变，只有钥匙是新的——按纪元判等会把新的那把挡在门外，订阅者就再也读不到。
    pub(crate) fn install_channel_key(&mut self, channel: ChannelId, key: ChannelKey, epoch: u32) {
        if let Some(installed) = self.channel_epochs.get(&channel) {
            if epoch < *installed {
                return;
            }
        }
        self.channels.insert(channel, key);
        self.channel_epochs.insert(channel, epoch);
    }

    /// 用这台设备的会话解开一条直聊正文：先当前的一条，再被它替换掉的那一条。
    ///
    /// 失败不会推进计数（解密先校验代次与计数，再解 AEAD），所以退回上一代是安全的一次重试。
    pub(crate) fn open_direct(
        &mut self,
        peer_device: &DeviceId,
        message: &meshline_crypto::SessionMessage,
    ) -> Option<Result<Vec<u8>, meshline_crypto::CryptoError>> {
        let slots = self.sessions.get_mut(peer_device)?;
        match slots.current.decrypt(message) {
            Ok(plaintext) => Some(Ok(plaintext)),
            Err(first) => match slots.previous.as_mut() {
                Some(previous) => Some(previous.decrypt(message)),
                None => Some(Err(first)),
            },
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_older_channel_key_never_rolls_the_epoch_back() {
        // 所有者重建频道时标识不变、纪元加一；重发的旧分发信封可能后到。让旧的覆盖新的，之后在
        // 新钥匙下封出来的消息就全都解不开了。
        let channel = ChannelId::from_bytes([7; 32]);
        let mut inbox = Inbox::default();
        let newer = ChannelKey::generate().expect("a key");
        let older = ChannelKey::generate().expect("a key");
        inbox.install_channel_key(channel, newer, 2);
        inbox.install_channel_key(channel, older, 1);
        assert_eq!(
            inbox.channel_key(&channel).map(|(_, epoch)| epoch),
            Some(2),
            "a lower epoch is ignored"
        );
        // 同一个纪元照装：`Channel::create` 的纪元恒为 0，所有者重建频道时正是「同纪元、新钥匙」。
        //
        // 代价要说清楚：分发信封里没有钥匙的身份，订阅者也读不到别人的频道名，所以同一个纪元的
        // 两个信封在收件人眼里无法区分。如果一份**被取代的旧**信封在更新的那份之后到达，旧钥匙会
        // 盖掉新的，直到再有一份分发信封到来。真正的修法是让纪元真的前进——那要 `Channel::create`
        // 在重建时抬高纪元并把它写进分发信封，属于 crypto 的决定，不在这里就地补。
        //
        // 这个行为目前没有测试：`ChannelKey` 不带 `PartialEq`、字节也不对外，判断「换没换」需要
        // crypto 侧给一个可比较的口子，或者用行为验（解一条在新钥匙下封出来的频道消息）。所以在
        // 这里只钉住「纪元不会倒退」。
        let duplicate = ChannelKey::generate().expect("a key");
        inbox.install_channel_key(channel, duplicate, 2);
        assert_eq!(inbox.channel_key(&channel).map(|(_, epoch)| epoch), Some(2));
    }
}
