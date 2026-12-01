//! 通道上的收发：帧的发送与把一段消息报文交给消息服务。

use meshline_core::NodeId;
use meshline_transport::{Channel, Inbound};

use crate::error::NodeError;
use crate::node::{Node, now_ms};
use crate::wire::NodeFrame;

/// 帧发送的重试次数（含第一次）。
const SEND_ATTEMPTS: u8 = 4;

impl Node {
    /// 把一帧交给通道。
    pub(crate) async fn send_frame(&self, to: NodeId, frame: NodeFrame) -> Result<(), NodeError> {
        let encoded = frame.encode();
        self.log(
            crate::config::LogLevel::Debug,
            &format!(
                "send {} bytes to {to} (first {:?})",
                encoded.len(),
                encoded.first()
            ),
        );
        // 刚握完手的对端偶尔会在连接事件到达之前拒绝一次开流（libp2p 的流协议协商要等连接就绪）。
        // 可重发的帧重试有限次；不可重发的帧（建会话、发分发信封）只发一次——写失败可能发生在
        // 写了一半之后，重发会把对端已经收下的那一条再送一遍。
        let attempts = if frame.is_replayable() {
            SEND_ATTEMPTS
        } else {
            1
        };
        let mut attempt = 0;
        loop {
            match self.channel.send(&to, &encoded).await {
                Ok(_) => return Ok(()),
                Err(error @ meshline_transport::ChannelError::PeerUnreachable { .. })
                    if attempt < attempts - 1 =>
                {
                    self.log(
                        crate::config::LogLevel::Debug,
                        &format!("retrying after {error}"),
                    );
                    attempt += 1;
                    tokio::time::sleep(std::time::Duration::from_millis(100 * attempt as u64))
                        .await;
                }
                Err(error) => return Err(error.into()),
            }
        }
    }

    /// 把分拣出来的一段消息报文交给消息服务，并按结果回确认。
    pub(crate) async fn deliver_message(&self, inbound: Inbound) -> Result<(), NodeError> {
        self.inbox.push(inbound)?;
        let outcome = {
            let mut service = self.message.lock().await;
            service.receive(self.inbox.as_ref(), now_ms()).await?
        };
        let acknowledgement = match &outcome {
            meshline_message::Received::Message {
                message,
                acknowledgement,
            } => {
                // 附件已经到本端，但本端还没取回它：把这条会话的封装密钥钉在附件上，握手换代不会
                // 让它的密钥被挤掉。
                if let Some(blob) = message.attachment() {
                    self.pin_seal(message.sender(), blob).await;
                }
                acknowledgement.as_ref()
            }
            meshline_message::Received::Duplicate {
                acknowledgement, ..
            } => acknowledgement.as_ref(),
            _ => None,
        };
        if let Some(delivery) = acknowledgement {
            self.send_frame(
                delivery.to_node(),
                NodeFrame::Message(delivery.bytes().as_bytes().to_vec()),
            )
            .await?;
        }
        Ok(())
    }
}
