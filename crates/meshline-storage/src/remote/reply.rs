//! 回执的形状、签名与编码：一条回执只在这里被构造一次。

use super::frame::{self, Refusal, ShardFrame};
use crate::shard::ShardDigest;

/// 一条回执的内容；签名与编码在 [`ShardService::sign_reply`] 一处完成。
pub(super) enum Reply {
    Stored,
    Bytes { digest: ShardDigest, body: Vec<u8> },
    Absent,
    Corrupt,
    Refused(Refusal),
}

impl Reply {
    pub(super) const fn kind(&self) -> u8 {
        match self {
            Self::Stored => frame::KIND_STORED,
            Self::Bytes { .. } => frame::KIND_BYTES,
            Self::Absent => frame::KIND_ABSENT,
            Self::Corrupt => frame::KIND_CORRUPT,
            Self::Refused(_) => frame::KIND_REFUSED,
        }
    }
}

impl super::server::ShardService {
    /// 用自己的设备钥匙给回执签名；签不出来就不回（对端会按超时当成不可达）。
    pub(super) fn sign_reply(
        &self,
        request: &ShardFrame,
        digest: &ShardDigest,
        reply: Reply,
    ) -> Option<Vec<u8>> {
        let proof = self
            .auth
            .prove(&frame::transcript(
                reply.kind(),
                request.key(),
                request.nonce(),
                digest,
            ))
            .ok()?;
        let key = *request.key();
        let nonce = *request.nonce();
        let frame = match reply {
            Reply::Stored => ShardFrame::Stored { key, nonce, proof },
            Reply::Bytes { digest, body } => ShardFrame::Bytes {
                key,
                nonce,
                digest,
                body,
                proof,
            },
            Reply::Absent => ShardFrame::Absent { key, nonce, proof },
            Reply::Corrupt => ShardFrame::Corrupt { key, nonce, proof },
            Reply::Refused(refusal) => ShardFrame::Refused {
                key,
                nonce,
                refusal,
                proof,
            },
        };
        frame.encode().ok()
    }
}
