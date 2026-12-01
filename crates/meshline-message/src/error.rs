//! `meshline-message` 的失败原因。

use meshline_core::{Error as CoreError, MessageId};
use meshline_incentive::IncentiveError;

use crate::{ConversationKind, MessageState, Milestone};

/// 消息服务的失败原因。
#[derive(Debug, thiserror::Error)]
pub enum MessageError {
    /// 该身份在这个会话里没有发布权。
    #[error("{actor} may not publish in this {kind:?}")]
    NotPermitted {
        /// 被拒绝的身份。
        actor: meshline_core::IdentityId,
        /// 会话类型。
        kind: ConversationKind,
    },
    /// 里程碑与当前状态不匹配。
    #[error("cannot apply {milestone} to a message in state {from}")]
    InvalidTransition {
        /// 当前状态。
        from: MessageState,
        /// 被拒绝的里程碑。
        milestone: Milestone,
    },
    /// 本端没有这条消息的痕迹。
    #[error("unknown message: {id}")]
    UnknownMessage {
        /// 被查询的消息。
        id: MessageId,
    },
    /// 正文还在本地队列里，不能先行发出。
    #[error("message {id} is still {state}, it cannot be dispatched yet")]
    NotReadyToDispatch {
        /// 被尝试发出的消息。
        id: MessageId,
        /// 该消息当前的状态。
        state: MessageState,
    },
    /// 存储层取不回正文密文。
    #[error("body of message {id} is missing from the content store")]
    BodyMissing {
        /// 正文缺失的消息。
        id: MessageId,
    },
    /// 通道发送失败。
    #[error("transport failed: {0}")]
    Transport(#[from] meshline_transport::ChannelError),
    /// 正文存放失败。
    #[error("content store failed: {0}")]
    Store(#[from] CoreError),
    /// 上链留痕失败。
    #[error("chain rejected the record: {0}")]
    Chain(#[from] IncentiveError),
}
