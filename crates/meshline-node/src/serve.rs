// SPDX-License-Identifier: GPL-3.0-or-later
//! 服务循环：把通道上的帧分拣成握手、频道分发与消息（规格「3. 消息层」）。
//!
//! 分拣只看头字节的用途，不看内容：消息帧原样交给 `MessageService::receive`，由它解封、去重、
//! 生成确认。收件人在这一层拿不到明文——终端侧解密发生在服务内部，节点只搬运封好的字节。
//!
//! 关停是「把手上的这一帧处理完」：`select!` 只在两帧之间看关停信号，所以不会把在途工作丢掉。

use std::sync::Arc;

use meshline_transport::{Channel, Inbound};

use crate::config::LogLevel;
use crate::error::NodeError;
use crate::node::Node;
use crate::wire::NodeFrame;

pub(crate) async fn run(node: Arc<Node>, mut shutdown: tokio::sync::watch::Receiver<bool>) {
    loop {
        // 订阅之后、开始服务之前就已经收到关停信号时，直接收工。
        if *shutdown.borrow() {
            break;
        }
        tokio::select! {
            changed = shutdown.changed() => {
                let stop = changed.is_err() || *shutdown.borrow();
                if stop {
                    break;
                }
            }
            inbound = node.channel.recv() => match inbound {
                Ok(inbound) => {
                    let from = inbound.from;
                    let kind = inbound.payload.first().copied().unwrap_or(255);
                    let size = inbound.payload.len();
                    node.log(
                        LogLevel::Debug,
                        &format!("inbound {size}-byte frame (kind {kind}) from {from}"),
                    );
                    if let Err(error) = dispatch(&node, inbound).await {
                        node.log(
                            LogLevel::Warn,
                            &format!("dropped a {size}-byte frame (kind {kind}) from {from}: {error}"),
                        );
                    }
                }
                Err(error) => {
                    node.log(LogLevel::Error, &format!("the channel stopped: {error}"));
                    break;
                }
            }
        }
    }
    node.log(LogLevel::Info, "serve loop stopped");
}

async fn dispatch(node: &Arc<Node>, inbound: Inbound) -> Result<(), NodeError> {
    let from = inbound.from;
    match NodeFrame::decode(&inbound.payload)? {
        NodeFrame::PrekeyRequest => {
            let reply = NodeFrame::Prekey(node.prekey_bytes()?);
            node.send_frame(from, reply).await
        }
        NodeFrame::Prekey(bytes) => node.store_bundle(&bytes).await,
        NodeFrame::Hello(bytes) => {
            node.accept_hello(&bytes).await?;
            node.send_frame(from, NodeFrame::SessionReady).await
        }
        NodeFrame::SessionReady => node.mark_ready(from).await,
        NodeFrame::Grant(bytes) => node.install_grant(from, &bytes).await,
        NodeFrame::Message(bytes) => {
            node.deliver_message(Inbound {
                from,
                payload: bytes,
            })
            .await
        }
        NodeFrame::ShardRequest(bytes) => {
            // 分片要碰盘，所以不在分拣循环上等它：交给有界服务池，回执由池里的任务发回去。
            // 额度满了就丢掉这一条（对端会重发），不把几十兆正文排进一个看不见的队列。
            if !node.storage.dispatch_shard(from, bytes) {
                node.log(
                    LogLevel::Debug,
                    &format!("shed one shard request from {from}: the serving pool is full"),
                );
            }
            Ok(())
        }
        NodeFrame::GroupLog(bytes) => node.install_group_log(from, &bytes).await,
        NodeFrame::GroupKey(bytes) => node.install_group_key(from, &bytes).await,
        NodeFrame::Subscribe(bytes) => node.install_subscribe_request(from, &bytes).await,
        NodeFrame::GroupKeyRequest(bytes) => node.install_group_key_request(from, &bytes).await,
        NodeFrame::ShardReply(bytes) => {
            node.storage.accept_reply(from, &bytes);
            Ok(())
        }
    }
}
