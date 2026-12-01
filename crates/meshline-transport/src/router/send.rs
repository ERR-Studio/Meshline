// SPDX-License-Identifier: GPL-3.0-or-later
//! 一次发送：按优先级取通道、逐帧交付、链路中途死亡时把在途帧挪到下一条通道。

use std::collections::VecDeque;

use meshline_core::NodeId;

use super::{Delivery, Migration, Router};
use crate::channel::ChannelKind;
use crate::error::ChannelError;

impl Router {
    /// 发送一个报文。
    ///
    /// # Errors
    ///
    /// 所有可用通道都拒绝该报文时返回最后一次通道错误；报文本身超限时立刻返回。
    pub async fn send(&self, peer: &NodeId, payload: &[u8]) -> Result<Delivery, ChannelError> {
        let frame = payload.to_vec();
        self.send_batch(peer, std::slice::from_ref(&frame)).await
    }

    /// 按顺序发送一段帧，链路中途死亡时把仍在途的帧迁移到下一条通道。
    ///
    /// 迁移是「至少一次」：接手的通道会重发未获回执的帧。去重属于上层语义，路由不猜测。
    ///
    /// # Errors
    ///
    /// 所有可用通道都拒绝时返回最后一次通道错误。
    pub async fn send_batch(
        &self,
        peer: &NodeId,
        frames: &[Vec<u8>],
    ) -> Result<Delivery, ChannelError> {
        let mut sessions = self.sessions.lock().await;
        let session = sessions.entry(*peer).or_default();
        let mut remaining: VecDeque<&Vec<u8>> = frames.iter().collect();
        let mut receipts = Vec::with_capacity(frames.len());
        let mut migrations = Vec::new();
        let mut last_error = None;

        while let Some(kind) = self.next_candidate(session) {
            let Some(channel) = self.channel(kind) else {
                break;
            };
            session.active = Some(kind);
            let mut failed = false;
            while let Some(frame) = remaining.front() {
                match channel.send(peer, frame).await {
                    Ok(receipt) => {
                        receipts.push(receipt);
                        remaining.pop_front();
                    }
                    Err(error) if error.is_channel_failure() => {
                        session.dead.insert(kind);
                        last_error = Some(error);
                        failed = true;
                        break;
                    }
                    Err(error) => return Err(error),
                }
            }
            if !failed {
                return Ok(Delivery {
                    channel: kind,
                    receipts,
                    migrations,
                });
            }
            if let Some(next) = self.next_candidate(session) {
                migrations.push(Migration {
                    from: kind,
                    to: next,
                    frames: remaining.len(),
                });
            }
        }

        Err(last_error.unwrap_or(ChannelError::NoAddress {
            peer: *peer,
            kind: self
                .policy
                .order()
                .first()
                .copied()
                .unwrap_or(ChannelKind::Internet),
        }))
    }
}
