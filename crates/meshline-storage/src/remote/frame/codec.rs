// SPDX-License-Identifier: GPL-3.0-or-later
//! 帧的解码：只接受一帧，长度前缀与字节数必须相符。
//!
//! 两条硬边界都在这里：帧长有一个上界（[`MAX_FRAME`]），并且长度前缀必须与正文实际字节数相符
//! ——否则一帧可以声称自己很短、实际很长，或者反过来。
//!
//! 分段帧的正文次序与整片帧一致，只是在摘要之后多一个八字节的分段描述（段号、段数、整片字节
//! 数），取段请求把这两个数换成（段号、接收上限）。

use super::{
    HEAD_LEN, OVERHEAD,
    kind::{
        KIND_ABSENT, KIND_BYTES, KIND_CHUNK, KIND_COMMIT, KIND_CORRUPT, KIND_DELETE, KIND_GET,
        KIND_GET_CHUNK, KIND_PUT, KIND_PUT_CHUNK, KIND_REFUSED, KIND_STORED,
    },
    malformed,
    shape::ShardFrame,
    wire::{Reader, VERSION},
};
use crate::StorageError;

/// 单帧字节上界：一片的上限加上全部定长开销。
pub const MAX_FRAME: usize = crate::stripe::MAX_SHARD_BYTES + OVERHEAD;

impl ShardFrame {
    /// 解回一帧。
    ///
    /// # Errors
    ///
    /// 字节数不足、版本不符、正文长度与实际不符、正文超过 [`MAX_FRAME`]、用途未知或某个定长
    /// 字段被截断、多出字节时返回错误。解码器不会为不可信的字节猜一个用途。
    pub fn decode(bytes: &[u8]) -> Result<Self, StorageError> {
        if bytes.len() < HEAD_LEN {
            return Err(malformed("a frame shorter than its own header"));
        }
        if bytes.len() > MAX_FRAME {
            return Err(malformed("the frame exceeds the shard frame limit"));
        }
        let kind = bytes[0];
        if bytes[1] != VERSION {
            return Err(malformed("unknown shard frame version"));
        }
        let declared =
            usize::try_from(u32::from_be_bytes([bytes[2], bytes[3], bytes[4], bytes[5]]))
                .map_err(|_| malformed("the frame length prefix does not fit this machine"))?;
        let body = &bytes[HEAD_LEN..];
        if declared != body.len() {
            return Err(malformed("the frame length prefix does not match its body"));
        }
        let mut reader = Reader::new(body);
        let frame = match kind {
            KIND_PUT | KIND_BYTES | KIND_PUT_CHUNK | KIND_CHUNK => {
                let key = reader.key()?;
                let nonce = reader.nonce()?;
                let digest = reader.digest()?;
                let meta = match kind {
                    KIND_PUT_CHUNK | KIND_CHUNK => Some(reader.meta()?),
                    _ => None,
                };
                let proof = reader.proof()?;
                let payload = reader.rest();
                match (kind, meta) {
                    (KIND_PUT, _) => Self::Put {
                        key,
                        nonce,
                        digest,
                        body: payload,
                        proof,
                    },
                    (KIND_BYTES, _) => Self::Bytes {
                        key,
                        nonce,
                        digest,
                        body: payload,
                        proof,
                    },
                    (KIND_PUT_CHUNK, Some(meta)) => Self::PutChunk {
                        key,
                        nonce,
                        digest,
                        meta,
                        body: payload,
                        proof,
                    },
                    (_, Some(meta)) => Self::Chunk {
                        key,
                        nonce,
                        digest,
                        meta,
                        body: payload,
                        proof,
                    },
                    (_, None) => {
                        return Err(malformed("a chunk frame carried no chunk description"));
                    }
                }
            }
            KIND_GET | KIND_GET_CHUNK => {
                let key = reader.key()?;
                let nonce = reader.nonce()?;
                let digest = reader.digest()?;
                if kind == KIND_GET {
                    let proof = reader.proof()?;
                    reader.done("a request carried unexpected trailing bytes")?;
                    Self::Get {
                        key,
                        nonce,
                        digest,
                        proof,
                    }
                } else {
                    let (index, max_body) = reader.wide()?;
                    let proof = reader.proof()?;
                    reader.done("a chunk request carried unexpected trailing bytes")?;
                    Self::GetChunk {
                        key,
                        nonce,
                        digest,
                        index,
                        max_body,
                        proof,
                    }
                }
            }
            KIND_COMMIT => {
                let key = reader.key()?;
                let nonce = reader.nonce()?;
                let digest = reader.digest()?;
                let meta = reader.meta()?;
                let proof = reader.proof()?;
                reader.done("a commit carried unexpected trailing bytes")?;
                Self::Commit {
                    key,
                    nonce,
                    digest,
                    meta,
                    proof,
                }
            }
            KIND_STORED => {
                let key = reader.key()?;
                let nonce = reader.nonce()?;
                let durable = reader.flag()?;
                let proof = reader.proof()?;
                reader.done("a stored reply carried unexpected trailing bytes")?;
                Self::Stored {
                    key,
                    nonce,
                    durable,
                    proof,
                }
            }
            KIND_DELETE | KIND_ABSENT | KIND_CORRUPT => {
                let key = reader.key()?;
                let nonce = reader.nonce()?;
                let proof = reader.proof()?;
                reader.done("a reply carried unexpected trailing bytes")?;
                match kind {
                    KIND_DELETE => Self::Delete { key, nonce, proof },
                    KIND_ABSENT => Self::Absent { key, nonce, proof },
                    _ => Self::Corrupt { key, nonce, proof },
                }
            }
            KIND_REFUSED => {
                let key = reader.key()?;
                let nonce = reader.nonce()?;
                let refusal = reader.refusal()?;
                let proof = reader.proof()?;
                reader.done("a refusal carried unexpected trailing bytes")?;
                Self::Refused {
                    key,
                    nonce,
                    refusal,
                    proof,
                }
            }
            _ => return Err(malformed("unknown shard frame kind")),
        };
        Ok(frame)
    }
}
