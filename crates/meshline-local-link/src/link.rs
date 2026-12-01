// SPDX-License-Identifier: GPL-3.0-or-later
//! 本地链路种类与通道（规格「传输层」）。
//!
//! 三条链路都实现同一个 [`Channel`]，并报告各自真实的特性档（见 [`crate::profile`]）。真实 OS
//! 绑定尚未接上：收发返回 [`ChannelError::Unavailable`]，并指名欠账的平台 API，绝不假装已经能
//! 连接（见 [`crate::adapters`]）。CI 用的确定性链路是 [`crate::sim`]，名字里就写明它是测试
//! 传输。

use async_trait::async_trait;
use meshline_core::NodeId;
use meshline_transport::{Capability, Channel, ChannelError, ChannelKind, Inbound, Receipt};

use crate::adapters;
use crate::profile::LinkProfile;

/// 规格明确要支持的本地链路。
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum LinkKind {
    /// 蓝牙，近场、低带宽。
    Bluetooth,
    /// Wi-Fi Direct，近场、较高带宽。
    WifiDirect,
    /// LoRa，远距、极低带宽。
    Lora,
}

impl LinkKind {
    /// 全部本地链路种类。
    pub const ALL: [Self; 3] = [Self::Bluetooth, Self::WifiDirect, Self::Lora];

    /// 映射到传输层的通道种类。
    #[must_use]
    pub const fn channel_kind(self) -> ChannelKind {
        match self {
            Self::Bluetooth => ChannelKind::Bluetooth,
            Self::WifiDirect => ChannelKind::WifiDirect,
            Self::Lora => ChannelKind::Lora,
        }
    }
}

/// 一条本地链路通道。
///
/// 协议栈尚未接入：任何收发都返回 [`ChannelError::Unavailable`]，并指向该链路待接的平台 API。
/// 这样装配代码可以照常持有它，而不会被一个假实现骗过去。
#[derive(Clone, Copy, Debug)]
pub struct LocalLinkChannel {
    profile: LinkProfile,
}

impl LocalLinkChannel {
    /// 按链路种类构造，`max_payload` 覆盖该链路的默认单帧上限。
    ///
    /// 装配层用它固定本端的分帧阈值；真实特性（带宽、时延、丢包）仍然来自链路特性档。
    #[must_use]
    pub const fn new(kind: LinkKind, max_payload: usize) -> Self {
        let mut profile = LinkProfile::of(kind);
        profile.mtu = max_payload;
        Self { profile }
    }

    /// 按链路种类构造，沿用该链路的真实单帧上限。
    #[must_use]
    pub const fn with_profile(kind: LinkKind) -> Self {
        Self {
            profile: LinkProfile::of(kind),
        }
    }

    /// 该通道使用的链路种类。
    #[must_use]
    pub const fn link_kind(self) -> LinkKind {
        match self.profile.kind {
            ChannelKind::Bluetooth => LinkKind::Bluetooth,
            ChannelKind::WifiDirect => LinkKind::WifiDirect,
            _ => LinkKind::Lora,
        }
    }

    /// 该链路待接的平台 API。
    #[must_use]
    pub fn pending_binding(self) -> &'static adapters::PendingBinding {
        adapters::pending(self.link_kind())
    }

    fn unavailable(self) -> ChannelError {
        ChannelError::Unavailable {
            kind: self.profile.kind,
            pending: self.pending_binding().next_step,
        }
    }
}

#[async_trait]
impl Channel for LocalLinkChannel {
    fn kind(&self) -> ChannelKind {
        self.profile.kind
    }

    fn capability(&self) -> Capability {
        self.profile.capability()
    }

    async fn send(&self, _peer: &NodeId, payload: &[u8]) -> Result<Receipt, ChannelError> {
        if payload.len() > self.profile.mtu {
            return Err(ChannelError::TooLarge {
                limit: self.profile.mtu,
                size: payload.len(),
                kind: self.profile.kind,
            });
        }
        Err(self.unavailable())
    }

    async fn recv(&self) -> Result<Inbound, ChannelError> {
        Err(self.unavailable())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_local_link_works_without_the_internet() {
        assert_eq!(LinkKind::ALL.len(), 3);
        for link in LinkKind::ALL {
            let channel = LocalLinkChannel::with_profile(link);
            assert!(!channel.kind().requires_internet(), "{link:?}");
            assert_eq!(channel.kind(), link.channel_kind());
            assert_eq!(channel.link_kind(), link);
        }
    }

    #[test]
    fn the_caller_can_override_the_frame_ceiling_without_losing_the_real_characteristics() {
        let channel = LocalLinkChannel::new(LinkKind::Lora, 1024);
        assert_eq!(channel.max_payload(), 1024);
        assert_eq!(
            channel.capability().bandwidth_bps,
            LinkProfile::lora().bandwidth_bps
        );
    }

    #[tokio::test]
    async fn local_links_refuse_to_fake_traffic() {
        let channel = LocalLinkChannel::with_profile(LinkKind::Lora);
        let peer = NodeId::from_bytes([4; NodeId::LEN]);
        let error = channel.send(&peer, b"ciphertext").await.err();
        match error {
            Some(ChannelError::Unavailable { pending, .. }) => {
                assert!(pending.contains("follow-up"), "{pending}");
            }
            other => panic!("expected Unavailable, got {other:?}"),
        }
        assert!(channel.recv().await.is_err());
    }
}
