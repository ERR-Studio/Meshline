//! 通道上的收发：帧的发送与把一段消息报文交给消息服务。

use meshline_core::NodeId;
use meshline_transport::{Channel, Inbound};

use crate::error::NodeError;
use crate::node::{Node, now_ms};
use crate::wire::NodeFrame;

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
        self.channel.send(&to, &encoded).await?;
        Ok(())
    }

    /// 把分拣出来的一段消息报文交给消息服务，并按结果回确认。
    pub(crate) async fn deliver_message(&self, inbound: Inbound) -> Result<(), NodeError> {
        self.inbox.push(inbound)?;
        let outcome = {
            let mut service = self.message.lock().await;
            service.receive(self.inbox.as_ref(), now_ms()).await?
        };
        if let meshline_message::Received::Message {
            acknowledgement: Some(delivery),
            ..
        }
        | meshline_message::Received::Duplicate {
            acknowledgement: Some(delivery),
            ..
        } = outcome
        {
            self.send_frame(
                delivery.to_node(),
                NodeFrame::Message(delivery.bytes().as_bytes().to_vec()),
            )
            .await?;
        }
        Ok(())
    }
}
