// SPDX-License-Identifier: GPL-3.0-or-later
//! 对端材料的登记：联系人、会话、群钥链与频道密钥。
//!
//! 这些都是装配时一次性喂进来的东西（`meshline-node` 负责收发它们），消息服务只记下来，
//! 不自己去发现、不查询任何中心目录（C-ID-1）。

use meshline_core::DeviceId;
use meshline_crypto::{
    ChannelGrant, ChannelId, ChannelKey, DeviceDescriptor, DevicePublicKeys, GroupId,
    IdentityPublic, SenderKeyDistribution, Session, SharedSecret,
};

use crate::error::MessageError;
use crate::inbox::ChannelKeyUpdate;

use super::MessageService;
use super::SealSlots;

impl MessageService {
    /// 把一台已知设备登记进本地联系人簿，连同它所属身份的设备登记簿。
    ///
    /// 设备登记簿决定「这台设备此刻是否仍被授权」：未登记、已吊销或授权过期的设备既收不到
    /// 新密文，也发不出能被受理的报文（C-DEV-1）。它必须跟着设备一起交进来。
    pub fn trust_device(
        &mut self,
        identity: IdentityPublic,
        keys: DevicePublicKeys,
        registry: meshline_crypto::device::DeviceRegistry,
    ) {
        self.book.insert(identity, keys, registry);
    }

    /// 登记一对设备之间已建立的会话。
    ///
    /// 一条会话给两件事用：直聊正文的加解密，以及这一对设备的封装共享密钥（ADR-0009：
    /// 外层不放封装，所以信封的封装密钥来自会话本身）。
    pub fn install_session(&mut self, device: &DevicePublicKeys, session: Session) {
        self.install_seal_secret(device.id(), session.sealing_secret());
        self.inbox.install_session(device.id(), session);
    }

    /// 只登记某台对端设备的封装密钥。
    ///
    /// 发送侧用：会话本身交给了发送句柄，本端封环仍需同一份密钥来开封回来的报文。
    pub fn install_seal_secret(&mut self, device: DeviceId, secret: SharedSecret) {
        match self.seals.get_mut(&device) {
            // 重新握手：当前的一条退成上一代，**不丢**——在路上用旧密钥封好的字节还等着被解开。
            Some(slots) => slots.shift(secret),
            None => {
                self.seals.insert(
                    device,
                    SealSlots {
                        current: secret,
                        previous: None,
                    },
                );
            }
        }
    }

    /// 登记一个群此刻的成员名单。
    ///
    /// 收件端用它做**成员门**：不在名单里的人发来的群消息一律拒绝，即使他手上还留着旧钥匙。
    /// 名单由装配层（`meshline-node`）在每次群记录应用之后刷新。
    pub fn install_group_members(
        &mut self,
        group: GroupId,
        members: impl IntoIterator<Item = meshline_core::IdentityId>,
    ) {
        self.group_members
            .insert(group, members.into_iter().collect());
    }

    /// 本端认为这个群此刻有哪些成员。
    #[must_use]
    pub fn group_members(
        &self,
        group: &GroupId,
    ) -> Option<&std::collections::BTreeSet<meshline_core::IdentityId>> {
        self.group_members.get(group)
    }

    /// 登记某个群发送设备的 sender-key 链。
    ///
    /// # Errors
    ///
    /// 分发记录签名不符、属于别的群或比本地缓存的纪元更旧时返回错误。
    pub fn install_group_chain(
        &mut self,
        sender: &DeviceDescriptor,
        distribution: &SenderKeyDistribution,
        group: GroupId,
    ) -> Result<(), MessageError> {
        Ok(self.inbox.install_chain(sender, distribution, group)?)
    }

    /// 登记订阅者从分发信封里取回的频道密钥。
    ///
    /// 返回这次登记做了什么：重发的旧信封（[`ChannelKeyUpdate::Stale`]）与同纪元的两把不同
    /// 钥匙（[`ChannelKeyUpdate::Conflicting`]）都被拒绝，本端留在原来那一代。
    ///
    /// # Errors
    ///
    /// 信封不是发给本设备的、签名不符或解封失败时返回错误。
    pub fn install_channel_grant(
        &mut self,
        owner: &IdentityPublic,
        grant: &ChannelGrant,
    ) -> Result<ChannelKeyUpdate, MessageError> {
        let key = grant.open(&self.device, owner)?;
        Ok(self.install_channel_key(*owner, grant.channel(), key, grant.epoch()))
    }

    /// 直接在端侧登记一把频道密钥（所有者侧或已确认的订阅者侧）。
    ///
    /// 需要更新的一代才真的换掉手里的钥匙；返回这次登记做了什么。
    pub fn install_channel_key(
        &mut self,
        owner: IdentityPublic,
        channel: ChannelId,
        key: ChannelKey,
        epoch: u32,
    ) -> ChannelKeyUpdate {
        let update = self.inbox.install_channel_key(channel, key, epoch);
        if !update.kept_previous() {
            self.channel_owners.insert(channel, owner);
        }
        update
    }
}
