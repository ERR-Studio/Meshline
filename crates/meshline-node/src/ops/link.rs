// SPDX-License-Identifier: GPL-3.0-or-later
//! 通道上的收发：帧的发送与把一段消息报文交给消息服务。

use std::sync::Arc;

use meshline_core::NodeId;
use meshline_transport::{Channel, Inbound};

use crate::NodeEvent;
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
        // 重试因此对每一帧都开着，代价是收件端必须能吃掉重复：建会话（`accept_hello`）与分发信封
        // （`install_grant`）都按原样去重，其余帧由消息层按消息编号去重。
        let attempts = SEND_ATTEMPTS;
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
    ///
    /// 消息锁被占着时（例如某个发送正夹着一次分片搬运在等对端的回执），这一段不在分拣循环里
    /// 排队等锁，而是交给一个独立任务：分拣循环必须继续跑，否则排队在它后面的分片回执永远送不到，
    /// 那次发送也就永远放不开锁。队列本身是先进先出的，谁先拿到锁不影响处理顺序。
    pub(crate) async fn deliver_message(
        self: &Arc<Self>,
        inbound: Inbound,
    ) -> Result<(), NodeError> {
        self.inbox.push(inbound)?;
        // 检查与取用必须是一件事：先试锁、放开、再等锁，中间那一刻别人就能把锁拿走，循环又卡回去。
        let guard = match self.message.try_lock() {
            Ok(guard) => guard,
            Err(_) => {
                let node = Arc::clone(self);
                tokio::spawn(async move {
                    if let Err(error) = node.drain_inbox().await {
                        node.log(
                            crate::config::LogLevel::Warn,
                            &format!("dropped a queued message: {error}"),
                        );
                    }
                });
                return Ok(());
            }
        };
        self.drain_inbox_from(guard).await
    }

    /// 把队列里的下一条交给消息服务，并按结果回确认。
    async fn drain_inbox(&self) -> Result<(), NodeError> {
        let guard = self.message.lock().await;
        self.drain_inbox_from(guard).await
    }

    async fn drain_inbox_from(
        &self,
        mut service: tokio::sync::MutexGuard<'_, meshline_message::MessageService>,
    ) -> Result<(), NodeError> {
        let outcome = match service.receive(self.inbox.as_ref(), now_ms()).await {
            Ok(outcome) => outcome,
            Err(error) => {
                drop(service);
                // 群消息读不了通常就是本端没有那个发送者的链：重启之后、或者对方换了链。要一次，
                // 再把错误照旧报上去——这一步不改变「这条消息这次没读成」这件事。
                if matches!(
                    error,
                    meshline_message::MessageError::NoSessionKey {
                        kind: meshline_message::ConversationKind::Group
                    }
                ) {
                    self.ask_group_keys().await;
                }
                return Err(error.into());
            }
        };
        // 重复报文只带回编号，正文还留在收件箱里。之前那次没能落盘的话（磁盘当时写不进去），
        // 这一次把正文取回来补记——否则那条消息会在「已经回过确认」之后凭空消失。
        let unpersisted = match &outcome {
            meshline_message::Received::Duplicate { id, .. } => service.received(id).cloned(),
            meshline_message::Received::Message { .. }
            | meshline_message::Received::Delivery { .. } => None,
        };
        // 锁只负责「从队列里取下一条」。回确认要拨号，可能等上整个直连超时；把锁带到那里，
        // 所有本地使用消息服务的地方都要陪着等。
        drop(service);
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
                // 收件端拿到了一条新消息：推给订阅者（外壳据此显示，不轮询）。没有订阅者时这条
                // send 失败并被丢掉，消息流程与没有这条接缝时完全一样。
                // 落盘之后才回确认。写不进去就不确认：发送方会重发，重发走重复分支再补记一次。
                if let Err(error) = self.record_inbound(message) {
                    self.log(
                        crate::config::LogLevel::Error,
                        &format!(
                            "kept a message unacknowledged because the log refused it: {error}"
                        ),
                    );
                    return Ok(());
                }
                self.announce(NodeEvent::Received(message.clone()));
                acknowledgement.as_ref()
            }
            meshline_message::Received::Duplicate {
                acknowledgement, ..
            } => {
                // 上一次没落盘：这次补记，记上了才继续回确认的路径。这一次还是写不进去，就不要
                // 回确认——回了确认发送方就停止重发，而这条消息只活在内存里，一重启就没了。
                if let Some(message) = &unpersisted {
                    if let Err(error) = self.record_inbound(message) {
                        self.log(
                            crate::config::LogLevel::Error,
                            &format!("kept a resent message unacknowledged: {error}"),
                        );
                        return Ok(());
                    }
                    self.announce(NodeEvent::Received(message.clone()));
                }
                acknowledgement.as_ref()
            }
            // 收到别端对一条本端消息的确认：状态推进了，推给订阅者。
            meshline_message::Received::Delivery { id, state } => {
                self.record_advance(*id, *state);
                self.announce(NodeEvent::Advanced {
                    id: *id,
                    state: *state,
                });
                None
            }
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
