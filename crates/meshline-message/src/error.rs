// SPDX-License-Identifier: GPL-3.0-or-later
//! `meshline-message` 的失败原因。

use meshline_core::{BlobId, DeviceId, IdentityId, MessageId};
use meshline_crypto::CryptoError;
use meshline_transport::ChannelError;

use crate::{
    conversation::ConversationKind,
    port::{BlobError, LedgerError},
    state::{MessageState, Milestone},
};

/// 消息服务的失败原因。
#[derive(Debug, thiserror::Error)]
pub enum MessageError {
    /// 该身份按权限矩阵在这个会话里没有该动作的权限。
    #[error("{actor} is not permitted to {action:?} in this {kind:?}")]
    NotPermitted {
        /// 被拒绝的身份。
        actor: IdentityId,
        /// 会话类型。
        kind: ConversationKind,
        /// 被拒绝的动作。
        action: crate::conversation::Permission,
    },
    /// 群管理动作不是群主密钥签发的。
    #[error("group {group} is owned by {owner}, the operation came from {actor}")]
    WrongGroupOwner {
        /// 群标识的文本形式。
        group: String,
        /// 记录的群主。
        owner: IdentityId,
        /// 声称执行管理的身份。
        actor: IdentityId,
    },
    /// 群管理记录的版本没有正好接上本地版本：重放或跳号。
    #[error("group {group} is at revision {expected}, the record is for {got}")]
    StaleGroupRecord {
        /// 群标识的文本形式。
        group: String,
        /// 本地期待的版本。
        expected: u64,
        /// 记录携带的版本。
        got: u64,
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
    /// 同一编号被重复创建。传输层的重复报文走的是另一条路径（幂等受理），这里只是本地错误。
    #[error("message {id} already exists locally")]
    DuplicateMessageId {
        /// 重复的编号。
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
    /// 本端没有这条消息的封好字节，取不回正文。
    #[error("sealed body of message {id} is missing")]
    BodyMissing {
        /// 正文缺失的消息。
        id: MessageId,
    },
    /// 正文超过单个封装桶能装下的上限，需要走存储层（P5），消息层不把正文分片。
    #[error("body is too large for one sealed bucket: {size} bytes")]
    BodyTooLarge {
        /// 正文大小。
        size: usize,
    },
    /// 附件超过单个封装桶能装下的上限，需要走存储层的分片（P5），消息层不分片。
    #[error("attachment is too large for one sealed bucket: {size} bytes")]
    AttachmentTooLarge {
        /// 附件明文大小。
        size: usize,
    },
    /// 收到的报文里带着本实现不认识的会话种类。
    #[error("unknown conversation kind tag: {tag}")]
    UnknownConversationKind {
        /// 报文里的标签值。
        tag: u8,
    },
    /// 这台设备不在本地联系人簿里（收发两个方向都会遇到）。
    #[error("device {device} is not in the local contact book")]
    UnknownDevice {
        /// 未登记的设备。
        device: DeviceId,
    },
    /// 该身份在本端已知的设备里没有可用收件设备。
    #[error("no known device for recipient {identity}")]
    NoRecipientDevice {
        /// 没有可用设备的身份。
        identity: IdentityId,
    },
    /// 这个会话在本端没有任何可送达的收件设备。
    #[error("this {kind:?} has no recipient device known locally")]
    NoRecipients {
        /// 会话类型。
        kind: ConversationKind,
    },
    /// 直聊句柄拿到的是别的会话种类。
    #[error("this handle is for a {expected:?} conversation, not {got:?}")]
    WrongConversationKind {
        /// 句柄要求的会话种类。
        expected: ConversationKind,
        /// 实际传入的会话种类。
        got: ConversationKind,
    },
    /// 附件没有存进内容存放接缝。
    #[error("attachment {blob} does not exist in the content store")]
    AttachmentMissing {
        /// 缺失的引用。
        blob: BlobId,
    },
    /// 密码学原语失败。
    #[error("crypto failed: {0}")]
    Crypto(#[from] CryptoError),
    /// 通道发送失败。
    #[error("transport failed: {0}")]
    Transport(#[from] ChannelError),
    /// 上链失败。
    #[error("ledger failed: {0}")]
    Ledger(#[from] LedgerError),
    /// 内容存放失败。
    #[error("content store failed: {0}")]
    Blob(#[from] BlobError),
    /// 本端没有与某台设备建立过会话，封装密钥缺失，因此无法把消息封给它。
    #[error("no sealing secret for device {device}")]
    NoSealSecret {
        /// 缺少封装密钥的设备。
        device: DeviceId,
    },
    /// 本端没有解开这类报文的钥匙：会话未建立、群钥链未登记或频道密钥缺失。
    #[error("no {kind:?} key is installed for this sender")]
    NoSessionKey {
        /// 需要哪种会话钥匙。
        kind: ConversationKind,
    },
    /// 确认来自一台不在期望集合里的设备。
    #[error("device {device} is not a recipient of message {id}")]
    UnexpectedAcknowledger {
        /// 被确认的消息。
        id: MessageId,
        /// 做了确认的设备。
        device: DeviceId,
    },
    /// 本端不知道某个收件设备走哪个端点。
    #[error("no transport address for device {device}")]
    NoRouteToDevice {
        /// 缺地址的设备。
        device: DeviceId,
    },
}
