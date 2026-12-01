//! 节点推过来的事件 → 本端记录 + 界面推送。
//!
//! 这是「收到的消息不用刷新就出现」的那一段：节点一收到就推一条 [`NodeEvent`]，这里把它记进本端，
//! 再交给外壳 emit 成 Tauri 事件。全程没有轮询。

use std::sync::Arc;

use meshline_message::ReceivedMessage;
use meshline_node::{Node, NodeEvent};
use tokio::sync::broadcast;

use super::host::NodeHost;
use super::view;
use crate::client::types::{MessageState, MessageView};

/// 外壳要推给界面的一条事件。
pub(crate) enum UiEvent {
    /// 一条收到的消息。
    Message(MessageView),
    /// 有推送事件在链路拥塞时被丢掉了：本端记录因此不完整，界面要如实说。
    Gap {
        /// 丢掉的条数。
        dropped: usize,
    },
    /// 一条本端发出的消息状态推进了。
    State {
        /// 会话标识。
        conversation_id: String,
        /// 消息标识。
        message_id: String,
        /// 推进后的状态。
        state: MessageState,
    },
}

/// 订阅节点的事件流，直到通道关闭。
pub(super) fn spawn(node: &Arc<Node>, host: Arc<NodeHost>) {
    let mut events = node.subscribe();
    tokio::spawn(async move {
        loop {
            match events.recv().await {
                Ok(NodeEvent::Received(message)) => {
                    let view = received(&host, &message);
                    if let Ok(mut transcript) = host.transcript().lock() {
                        transcript.record(view.clone(), None);
                    }
                    host.emit(UiEvent::Message(view));
                }
                Ok(NodeEvent::Advanced { id, state }) => {
                    let conversation_id = host
                        .transcript()
                        .lock()
                        .ok()
                        .and_then(|transcript| transcript.conversation_of(&id));
                    if let Some(conversation_id) = conversation_id {
                        host.emit(UiEvent::State {
                            conversation_id,
                            message_id: id.to_string(),
                            state: view::state(state),
                        });
                    }
                }
                // 订阅者慢了，最早的几条被丢掉。丢掉的入站消息没有第二条路径能补回来（节点的重发
                // 会被它自己去重），所以这里把漏掉的条数如实交给界面，而不是当作没发生。
                Err(broadcast::error::RecvError::Lagged(dropped)) => {
                    host.emit(UiEvent::Gap {
                        dropped: usize::try_from(dropped).unwrap_or(usize::MAX),
                    });
                }
                Err(_) => break,
            }
        }
    });
}

/// 一条入站消息 → 界面上的气泡。发送者名字取自节点自己的联系人簿。
fn received(host: &NodeHost, message: &ReceivedMessage) -> MessageView {
    let sender = message.sender();
    let sender_label = host
        .contacts("incoming")
        .ok()
        .and_then(|contacts| {
            contacts
                .iter()
                .find(|contact| contact.identity() == sender)
                .map(|contact| contact.name().to_owned())
        })
        .unwrap_or_else(|| meshline_crypto::Fingerprint::of(&sender).to_text());
    MessageView {
        id: message.id().to_string(),
        conversation_id: view::conversation_id(sender),
        sender_label,
        sent_at_ms: meshline_node::node::now_ms(),
        // 到达本端就是「已投递」：这是接收方视角的终点，不代表已读（C-MSG-5）。
        state: MessageState::Delivered,
        from_self: false,
        body: body_text(message.body()),
    }
}

/// 正文按 UTF-8 文本显示；不是文本时如实说清楚，不做有损解码假装它是字。
fn body_text(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => format!("（这条正文不是 UTF-8 文本，{} 字节）", bytes.len()),
    }
}
