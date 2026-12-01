//! 帧的编解码。
//!
//! 编码只产出一帧；解码只接受一帧。两条硬边界都在这里：帧长有一个上界（[`MAX_FRAME`]），并且
//! 长度前缀必须与正文实际字节数相符——否则一帧可以声称自己很短、实际很长，或者反过来。

use super::{
    HEAD_LEN, OVERHEAD,
    kind::{
        KIND_ABSENT, KIND_BYTES, KIND_CORRUPT, KIND_DELETE, KIND_GET, KIND_PUT, KIND_REFUSED,
        KIND_STORED, ShardProof,
    },
    malformed,
    shape::ShardFrame,
    wire::{Reader, VERSION, key_bytes},
};
use crate::StorageError;

/// 单帧字节上界：一片的上限加上全部定长开销。
pub const MAX_FRAME: usize = crate::stripe::MAX_SHARD_BYTES + OVERHEAD;

fn write_proof(out: &mut Vec<u8>, proof: &ShardProof) {
    out.extend_from_slice(proof.device.as_bytes());
    out.extend_from_slice(&proof.signature);
}

impl ShardFrame {
    /// 编成一帧。
    ///
    /// # Errors
    ///
    /// 分片字节超过一帧的预算时返回错误：超界要在本端拒绝，而不是让对方去处理一个它无法安全
    /// 分配的长度。
    pub fn encode(&self) -> Result<Vec<u8>, StorageError> {
        let kind = self.kind();
        let mut body = Vec::with_capacity(OVERHEAD);
        if let Some(key) = Some(self.key()) {
            body.extend_from_slice(&key_bytes(key));
        }
        body.extend_from_slice(self.nonce());
        if let Some(digest) = self.digest() {
            body.extend_from_slice(digest.as_bytes());
        }
        if let Some(refusal) = self.refusal() {
            body.push(refusal.code());
        }
        write_proof(&mut body, self.proof());
        body.extend_from_slice(self.body());

        if HEAD_LEN + body.len() > MAX_FRAME {
            return Err(malformed("the shard is too large for one frame"));
        }
        let len = u32::try_from(body.len()).map_err(|_| malformed("the shard is too large"))?;
        let mut out = Vec::with_capacity(HEAD_LEN + body.len());
        out.extend_from_slice(&[kind, VERSION]);
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(&body);
        Ok(out)
    }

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
            KIND_PUT | KIND_BYTES => {
                let key = reader.key()?;
                let nonce = reader.nonce()?;
                let digest = reader.digest()?;
                let proof = reader.proof()?;
                let body = reader.rest();
                if kind == KIND_PUT {
                    Self::Put {
                        key,
                        nonce,
                        digest,
                        body,
                        proof,
                    }
                } else {
                    Self::Bytes {
                        key,
                        nonce,
                        digest,
                        body,
                        proof,
                    }
                }
            }
            KIND_GET => Self::Get {
                key: reader.key()?,
                nonce: reader.nonce()?,
                digest: reader.digest()?,
                proof: reader.proof()?,
            },
            KIND_DELETE | KIND_STORED | KIND_ABSENT | KIND_CORRUPT => {
                let key = reader.key()?;
                let nonce = reader.nonce()?;
                let proof = reader.proof()?;
                reader.done("a reply carried unexpected trailing bytes")?;
                match kind {
                    KIND_DELETE => Self::Delete { key, nonce, proof },
                    KIND_STORED => Self::Stored { key, nonce, proof },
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
