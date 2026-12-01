//! 本地链路种类与通道骨架（规格「传输层」）。

use async_trait::async_trait;
use meshline_core::NodeId;
use meshline_transport::{Channel, ChannelError, ChannelKind, Inbound, Receipt};

/// 规格明确要支持的本地链路。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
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
/// 协议栈尚未接入：任何收发都返回 [`ChannelError::Unavailable`]，并指向未定的链路发现策略。
/// 这样装配代码可以照常持有它，而不会被一个假实现骗过去。
#[derive(Clone, Copy, Debug)]
pub struct LocalLinkChannel {
    kind: LinkKind,
    max_payload: usize,
}

impl LocalLinkChannel {
    /// 按链路种类构造，`max_payload` 是该链路的单帧上限。
    #[must_use]
    pub const fn new(kind: LinkKind, max_payload: usize) -> Self {
        Self { kind, max_payload }
    }

    /// 该通道使用的链路种类。
    #[must_use]
    pub const fn link_kind(self) -> LinkKind {
        self.kind
    }
}

const PENDING: &str = "spec 传输层 (local link discovery policy)";

#[async_trait]
impl Channel for LocalLinkChannel {
    fn kind(&self) -> ChannelKind {
        self.kind.channel_kind()
    }

    fn max_payload(&self) -> usize {
        self.max_payload
    }

    async fn send(&self, _peer: &NodeId, _payload: &[u8]) -> Result<Receipt, ChannelError> {
        Err(ChannelError::Unavailable {
            kind: self.kind.channel_kind(),
            pending: PENDING,
        })
    }

    async fn recv(&self) -> Result<Inbound, ChannelError> {
        Err(ChannelError::Unavailable {
            kind: self.kind.channel_kind(),
            pending: PENDING,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_local_link_works_without_the_internet() {
        assert_eq!(LinkKind::ALL.len(), 3);
        for link in LinkKind::ALL {
            let channel = LocalLinkChannel::new(link, 256);
            assert!(!channel.kind().requires_internet(), "{link:?}");
            assert_eq!(channel.kind(), link.channel_kind());
        }
    }

    #[tokio::test]
    async fn local_links_refuse_to_fake_traffic() {
        let channel = LocalLinkChannel::new(LinkKind::Lora, 256);
        let peer = NodeId::from_bytes([4; NodeId::LEN]);
        assert!(channel.send(&peer, b"ciphertext").await.is_err());
        assert!(channel.recv().await.is_err());
    }
}
