// SPDX-License-Identifier: GPL-3.0-or-later
//! 记录的线格式：定长头 + 显式长度前缀的正文。
//!
//! 版本字节放在最前面：以后换编码时，旧日志的解码器可以明确拒绝而不是猜。三种记录共用一套字节
//! 布局，读取方按 `kind` 分派——出现未知 kind 说明日志被写坏了，读取到此为止。

use meshline_core::{IdentityId, MessageId};

use crate::error::NodeError;

use super::{
    Direction, KIND_HIDE, KIND_MESSAGE, KIND_STATE, Record, VERSION, fixed, state_of, state_tag,
    take,
};

impl Record {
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
