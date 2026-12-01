//! 通道失败原因。

use meshline_core::NodeId;

use crate::ChannelKind;

/// 任一通道实现可能返回的错误。
///
/// 各链路实现把自有错误收敛到这里，上层因此不需要认识 libp2p、蓝牙栈或 LoRa 驱动的类型。
#[derive(Debug, thiserror::Error)]
pub enum ChannelError {
    /// 该链路还没有实现，附上欠账的决策来源。
    #[error("channel {kind:?} is not wired up yet: pending {pending}")]
    Unavailable {
        /// 未接线的链路种类。
        kind: ChannelKind,
        /// 欠账的决策来源，例如 `spec §9 item 3`。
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
}
