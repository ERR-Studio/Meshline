//! 一条历史记录的线格式：定长头 + 显式长度前缀的正文。
//!
//! 版本字节放在最前面：以后换编码时，旧日志的解码器可以明确拒绝而不是猜。三种记录共用一套
//! 字节布局，读取方按 `kind` 分派——没有「未知 kind 就跳过」，出现未知 kind 说明日志被写坏了，
//! 读取到此为止。
//!
//! 这里不放会话标识：一个文件就是一个会话，文件名已经说明了它。

use meshline_core::{IdentityId, MessageId};
use meshline_message::MessageState;

use crate::error::NodeError;

/// 记录格式的版本。
const VERSION: u8 = 1;

const KIND_MESSAGE: u8 = 1;
const KIND_HIDE: u8 = 2;
const KIND_STATE: u8 = 3;

/// 一条消息是谁放进去的。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Direction {
    /// 本端发出的。
    Outbound,
    /// 收到的。
    Inbound,
}

impl Direction {
    const fn tag(self) -> u8 {
        match self {
            Self::Outbound => 0,
            Self::Inbound => 1,
        }
    }

    const fn from_tag(tag: u8) -> Option<Self> {
        match tag {
            0 => Some(Self::Outbound),
            1 => Some(Self::Inbound),
            _ => None,
        }
    }
}

/// 日志里的一条记录。日志是追加写的，所以状态推进、软删除也都是新记录，不改旧记录。
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Record {
    /// 一条消息进入历史。
    Message {
        /// 本文件内的单调序号。
        seq: u64,
        /// 消息编号。
        id: MessageId,
        /// 谁放进去的。
        direction: Direction,
        /// 发送方身份。本端发出的消息也是本端身份。
        sender: IdentityId,
        /// 创建时间（毫秒）。
        sent_at_ms: u64,
        /// 写入时的状态。
        state: MessageState,
        /// 正文。
        body: Vec<u8>,
    },
    /// 本端软删除：记录不删，只是不再展示。
    Hide {
        /// 本文件内的单调序号。
        seq: u64,
        /// 被隐藏的消息。
        id: MessageId,
    },
    /// 三态状态推进。
    State {
        /// 本文件内的单调序号。
        seq: u64,
        /// 推进的消息。
        id: MessageId,
        /// 推进后的状态。
        state: MessageState,
    },
}

impl Record {
    /// 这条记录的序号。
    #[must_use]
    pub const fn seq(&self) -> u64 {
        match self {
            Self::Message { seq, .. } | Self::Hide { seq, .. } | Self::State { seq, .. } => *seq,
        }
    }

    /// 编成一段字节。
    ///
    /// # Errors
    ///
    /// 正文超过 `u32` 能表达的长度时返回错误（单条正文远小于此，出现它说明调用方传错了东西）。
    pub fn encode(&self) -> Result<Vec<u8>, NodeError> {
        let mut out = Vec::with_capacity(128);
        out.push(VERSION);
        match self {
            Self::Message {
                seq,
                id,
                direction,
                sender,
                sent_at_ms,
                state,
                body,
            } => {
                out.push(KIND_MESSAGE);
                out.extend_from_slice(&seq.to_be_bytes());
                out.extend_from_slice(id.as_bytes());
                out.push(direction.tag());
                out.extend_from_slice(sender.as_bytes());
                out.extend_from_slice(&sent_at_ms.to_be_bytes());
                out.push(state_tag(*state));
                let len = u32::try_from(body.len()).map_err(|_| NodeError::Malformed {
                    what: "a history record body does not fit in a record",
                })?;
                out.extend_from_slice(&len.to_be_bytes());
                out.extend_from_slice(body);
            }
            Self::Hide { seq, id } => {
                out.push(KIND_HIDE);
                out.extend_from_slice(&seq.to_be_bytes());
                out.extend_from_slice(id.as_bytes());
            }
            Self::State { seq, id, state } => {
                out.push(KIND_STATE);
                out.extend_from_slice(&seq.to_be_bytes());
                out.extend_from_slice(id.as_bytes());
                out.push(state_tag(*state));
            }
        }
        Ok(out)
    }

    /// 解回一条记录，返回它与读到的字节数。
    ///
    /// # Errors
    ///
    /// 版本不认识、长度不足或状态标签不认识时返回错误；调用方据此认定日志到此为止。
    pub fn decode(bytes: &[u8]) -> Result<(Self, usize), NodeError> {
        let mut cursor = 0_usize;
        let version = take(bytes, &mut cursor, 1)?[0];
        if version != VERSION {
            return Err(NodeError::Malformed {
                what: "a history record carries an unknown format version",
            });
        }
        let kind = take(bytes, &mut cursor, 1)?[0];
        let seq = u64::from_be_bytes(fixed(take(bytes, &mut cursor, 8)?)?);
        let id = MessageId::from_bytes(fixed(take(bytes, &mut cursor, 32)?)?);
        let record = match kind {
            KIND_MESSAGE => {
                let unknown = NodeError::Malformed {
                    what: "a history record carries an unknown direction",
                };
                let direction =
                    Direction::from_tag(take(bytes, &mut cursor, 1)?[0]).ok_or(unknown)?;
                let sender = IdentityId::from_bytes(fixed(take(bytes, &mut cursor, 32)?)?);
                let sent_at_ms = u64::from_be_bytes(fixed(take(bytes, &mut cursor, 8)?)?);
                let state = state_of(take(bytes, &mut cursor, 1)?[0])?;
                let len = u32::from_be_bytes(fixed(take(bytes, &mut cursor, 4)?)?) as usize;
                let body = take(bytes, &mut cursor, len)?.to_vec();
                Self::Message {
                    seq,
                    id,
                    direction,
                    sender,
                    sent_at_ms,
                    state,
                    body,
                }
            }
            KIND_HIDE => Self::Hide { seq, id },
            KIND_STATE => Self::State {
                seq,
                id,
                state: state_of(take(bytes, &mut cursor, 1)?[0])?,
            },
            _ => {
                return Err(NodeError::Malformed {
                    what: "a history record carries an unknown kind",
                });
            }
        };
        Ok((record, cursor))
    }
}

const fn state_tag(state: MessageState) -> u8 {
    match state {
        MessageState::LocalPendingChain => 0,
        MessageState::OnChainPendingDelivery => 1,
        MessageState::Delivered => 2,
    }
}

fn state_of(tag: u8) -> Result<MessageState, NodeError> {
    match tag {
        0 => Ok(MessageState::LocalPendingChain),
        1 => Ok(MessageState::OnChainPendingDelivery),
        2 => Ok(MessageState::Delivered),
        _ => Err(NodeError::Malformed {
            what: "a history record carries an unknown message state",
        }),
    }
}

fn take<'a>(bytes: &'a [u8], cursor: &mut usize, len: usize) -> Result<&'a [u8], NodeError> {
    let end = cursor.checked_add(len).ok_or(NodeError::Malformed {
        what: "a history record declares a length past the end of the file",
    })?;
    let slice = bytes.get(*cursor..end).ok_or(NodeError::Malformed {
        what: "a history record is shorter than its own length fields",
    })?;
    *cursor = end;
    Ok(slice)
}

fn fixed<const N: usize>(bytes: &[u8]) -> Result<[u8; N], NodeError> {
    bytes.try_into().map_err(|_| NodeError::Malformed {
        what: "a history record field is not the width it claims",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(body: &[u8]) -> Record {
        Record::Message {
            seq: 7,
            id: MessageId::from_bytes([3; 32]),
            direction: Direction::Inbound,
            sender: IdentityId::from_bytes([5; 32]),
            sent_at_ms: 1_796_106_945_000,
            state: MessageState::Delivered,
            body: body.to_vec(),
        }
    }

    #[test]
    fn every_record_kind_round_trips() {
        for record in [
            message(b"hello"),
            message(b""),
            Record::Hide {
                seq: 8,
                id: MessageId::from_bytes([3; 32]),
            },
            Record::State {
                seq: 9,
                id: MessageId::from_bytes([3; 32]),
                state: MessageState::OnChainPendingDelivery,
            },
        ] {
            let bytes = record.encode().expect("encodes");
            let (decoded, used) = Record::decode(&bytes).expect("decodes");
            assert_eq!(decoded, record);
            assert_eq!(used, bytes.len());
        }
    }

    #[test]
    fn truncated_and_unknown_bytes_are_refused() {
        let bytes = message(b"hello").encode().expect("encodes");
        for cut in 0..bytes.len() {
            assert!(Record::decode(&bytes[..cut]).is_err(), "cut at {cut}");
        }
        let mut wrong_version = bytes.clone();
        wrong_version[0] = 9;
        assert!(Record::decode(&wrong_version).is_err());
        let mut wrong_kind = bytes;
        wrong_kind[1] = 9;
        assert!(Record::decode(&wrong_kind).is_err());
    }
}
