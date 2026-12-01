//! 互联网通道实现（规格「2. 网络层」）。
//!
//! 目前只有通道的形状与连接计划，没有真实网络栈：发送与接收一律返回
//! [`ChannelError::Unavailable`]，附带欠账的规格条款。这样调用方不会误以为已经能联网，
//! 装配代码也已经可以按 [`Channel`] 依赖它。

use async_trait::async_trait;
use meshline_core::NodeId;
use meshline_transport::{Channel, ChannelError, ChannelKind, Inbound, Receipt};

use crate::plan::{DialPlan, RelayAvailability};

/// 互联网通道：打洞直连优先，中继可选。
#[derive(Clone, Debug)]
pub struct InternetChannel {
    plan: DialPlan,
    max_payload: usize,
}

impl InternetChannel {
    /// 按中继可用性构造通道。`max_payload` 是单帧上限，真实的 MTU 协商由 ADR 之后决定。
    #[must_use]
    pub fn new(relay: RelayAvailability, max_payload: usize) -> Self {
        Self {
            plan: DialPlan::for_peer(relay),
            max_payload,
        }
    }

    /// 当前连接计划。
    #[must_use]
    pub fn plan(&self) -> &DialPlan {
        &self.plan
    }
}

#[async_trait]
impl Channel for InternetChannel {
    fn kind(&self) -> ChannelKind {
        ChannelKind::Internet
    }

    fn max_payload(&self) -> usize {
        self.max_payload
    }

    async fn send(&self, _peer: &NodeId, _payload: &[u8]) -> Result<Receipt, ChannelError> {
        Err(ChannelError::Unavailable {
            kind: ChannelKind::Internet,
            pending: "spec §9 item 3 (hole punching strategy)",
        })
    }

    async fn recv(&self) -> Result<Inbound, ChannelError> {
        Err(ChannelError::Unavailable {
            kind: ChannelKind::Internet,
            pending: "spec §9 item 3 (hole punching strategy)",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn reports_internet_dependency_and_refuses_to_fake_traffic() {
        let channel = InternetChannel::new(RelayAvailability::Unavailable, 1200);
        assert_eq!(channel.kind(), ChannelKind::Internet);
        assert!(channel.kind().requires_internet());
        assert_eq!(channel.max_payload(), 1200);

        let peer = NodeId::from_bytes([3; NodeId::LEN]);
        let error = channel.send(&peer, b"ciphertext").await.err();
        match error {
            Some(ChannelError::Unavailable { pending, .. }) => {
                assert!(pending.contains("item 3"));
            }
            other => panic!("expected Unavailable, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn receive_is_not_implemented_either() {
        let channel = InternetChannel::new(RelayAvailability::Available, 1200);
        assert!(channel.recv().await.is_err());
        assert!(channel.plan().has_relay_fallback());
    }
}
