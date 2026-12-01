//! 内存回环通道。
//!
//! 只用于装配、冒烟测试与本地演示：发出的一切报文立刻回到本端队列。它不是网络实现，也不应
//! 出现在任何真实角色的装配里。保留它是因为上层（消息服务、存储写入路径）需要一个不依赖
//! IPv4 或蓝牙栈的确定性通道来跑逻辑。

use async_trait::async_trait;
use meshline_core::NodeId;
use tokio::sync::{Mutex, mpsc};

use crate::channel::{Channel, ChannelKind, Inbound, Receipt};
use crate::error::ChannelError;

/// 把报文原样回环给本端的通道。
#[derive(Debug)]
pub struct Loopback {
    local: NodeId,
    kind: ChannelKind,
    max_payload: usize,
    sender: mpsc::UnboundedSender<Inbound>,
    receiver: Mutex<mpsc::UnboundedReceiver<Inbound>>,
}

impl Loopback {
    /// 建立一条回环通道。`max_payload` 模拟链路的单帧上限。
    #[must_use]
    pub fn new(local: NodeId, kind: ChannelKind, max_payload: usize) -> Self {
        let (sender, receiver) = mpsc::unbounded_channel();
        Self {
            local,
            kind,
            max_payload,
            sender,
            receiver: Mutex::new(receiver),
        }
    }
}

#[async_trait]
impl Channel for Loopback {
    fn kind(&self) -> ChannelKind {
        self.kind
    }

    fn max_payload(&self) -> usize {
        self.max_payload
    }

    async fn send(&self, _peer: &NodeId, payload: &[u8]) -> Result<Receipt, ChannelError> {
        if payload.len() > self.max_payload {
            return Err(ChannelError::TooLarge {
                limit: self.max_payload,
                size: payload.len(),
                kind: self.kind,
            });
        }
        let inbound = Inbound {
            from: self.local,
            payload: payload.to_vec(),
        };
        self.sender
            .send(inbound)
            .map_err(|_| ChannelError::PeerUnreachable { peer: self.local })?;
        Ok(Receipt {
            bytes: payload.len(),
        })
    }

    async fn recv(&self) -> Result<Inbound, ChannelError> {
        self.receiver
            .lock()
            .await
            .recv()
            .await
            .ok_or(ChannelError::PeerUnreachable { peer: self.local })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn frames_come_back_verbatim() {
        let local = NodeId::from_bytes([9; NodeId::LEN]);
        let channel = Loopback::new(local, ChannelKind::Bluetooth, 64);
        let receipt = channel
            .send(&local, b"ciphertext")
            .await
            .expect("loopback send");
        assert_eq!(receipt.bytes, 10);

        let inbound = channel.recv().await.expect("loopback recv");
        assert_eq!(inbound.from, local);
        assert_eq!(inbound.payload, b"ciphertext");
    }

    #[tokio::test]
    async fn oversized_frames_are_refused_before_transmission() {
        let local = NodeId::from_bytes([9; NodeId::LEN]);
        let channel = Loopback::new(local, ChannelKind::Lora, 8);
        let error = channel.send(&local, &[0u8; 9]).await.err();
        assert!(matches!(error, Some(ChannelError::TooLarge { .. })));
    }
}
