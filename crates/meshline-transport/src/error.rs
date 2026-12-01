// SPDX-License-Identifier: GPL-3.0-or-later
//! 通道失败原因。

use std::time::Duration;

use meshline_core::NodeId;

use crate::ChannelKind;

/// 任一通道实现可能返回的错误。
///
/// 各链路实现把自有错误收敛到这里，上层因此不需要认识 libp2p、蓝牙栈或 LoRa 驱动的类型。
#[derive(Debug, thiserror::Error)]
pub enum ChannelError {
    /// 该链路还没有接线，附上欠账的决策来源或后续工作。
    #[error("channel {kind:?} is not wired up yet: pending {pending}")]
    Unavailable {
        /// 未接线的链路种类。
        kind: ChannelKind,
        /// 欠账的决策来源或后续工作。
        pending: &'static str,
    },
    /// 报文超过链路单帧上限。
    #[error("payload of {size} bytes exceeds the {limit}-byte limit of {kind:?}")]
    TooLarge {
        /// 链路的单帧上限。
        limit: usize,
        /// 本次报文大小。
        size: usize,
        /// 报文尝试使用的链路。
        kind: ChannelKind,
    },
    /// 对端端点当前不可达。
    #[error("peer {peer} is unreachable")]
    PeerUnreachable {
        /// 不可达的端点。
        peer: NodeId,
    },
    /// 该通道没有这个对端的地址，需要先用 [`crate::Channel::register`] 登记。
    #[error("peer {peer} has no {kind:?} endpoint registered")]
    NoAddress {
        /// 缺少地址的对端。
        peer: NodeId,
        /// 缺少地址的链路。
        kind: ChannelKind,
    },
    /// 对端发来的字节不符合帧格式，或超过单帧上限。
    #[error("malformed frame on {kind:?}: {reason}")]
    Malformed {
        /// 出问题的链路。
        kind: ChannelKind,
        /// 具体原因。
        reason: &'static str,
    },
    /// 链路已关闭，之后不会再有任何报文。
    #[error("channel {kind:?} is closed")]
    Closed {
        /// 关闭的链路。
        kind: ChannelKind,
    },
    /// 在给定时间内没有建立连接。
    #[error("channel {kind:?} timed out after {after:?}")]
    Timeout {
        /// 超时的链路。
        kind: ChannelKind,
        /// 等待的时长。
        after: Duration,
    },
}

impl ChannelError {
    /// 这个错误是否意味着「本通道对该对端已经不可用」，可以迁移到别的通道。
    ///
    /// [`Self::TooLarge`] 与 [`Self::Malformed`] 不是通道故障，是报文本身的问题，迁移也解决不了。
    #[must_use]
    pub const fn is_channel_failure(&self) -> bool {
        matches!(
            self,
            Self::PeerUnreachable { .. }
                | Self::NoAddress { .. }
                | Self::Closed { .. }
                | Self::Timeout { .. }
                | Self::Unavailable { .. }
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payload_problems_are_not_channel_failures() {
        let too_large = ChannelError::TooLarge {
            limit: 8,
            size: 9,
            kind: ChannelKind::Lora,
        };
        let malformed = ChannelError::Malformed {
            kind: ChannelKind::WifiDirect,
            reason: "bad length prefix",
        };
        assert!(!too_large.is_channel_failure());
        assert!(!malformed.is_channel_failure());
    }

    #[test]
    fn link_problems_are_channel_failures() {
        let peer = NodeId::from_bytes([1; NodeId::LEN]);
        for error in [
            ChannelError::PeerUnreachable { peer },
            ChannelError::NoAddress {
                peer,
                kind: ChannelKind::Bluetooth,
            },
            ChannelError::Closed {
                kind: ChannelKind::Internet,
            },
            ChannelError::Timeout {
                kind: ChannelKind::Internet,
                after: Duration::from_secs(8),
            },
            ChannelError::Unavailable {
                kind: ChannelKind::Lora,
                pending: "OS binding",
            },
        ] {
            assert!(error.is_channel_failure(), "{error}");
        }
    }
}
