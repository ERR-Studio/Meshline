//! 用途码、拒绝理由与签名。

use meshline_core::DeviceId;

/// 放一片。
pub const KIND_PUT: u8 = 1;
/// 取一片。
pub const KIND_GET: u8 = 2;
/// 删一片。协议保留这个用途，只为让对端能明确拒绝它（`C-MSG-4`）。
pub const KIND_DELETE: u8 = 3;
/// 已经收下。
pub const KIND_STORED: u8 = 4;
/// 这就是那一片。
pub const KIND_BYTES: u8 = 5;
/// 没有这一片。
pub const KIND_ABSENT: u8 = 6;
/// 拒绝（配额、身份、越权）。
pub const KIND_REFUSED: u8 = 7;
/// 本端存的那一片已经坏了。
pub const KIND_CORRUPT: u8 = 8;

/// 对端给出的拒绝理由。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refusal {
    /// 这个对端能接的分片已经到顶。
    Quota,
    /// 对端不承认这个身份，或它的设备已经不可用。
    Untrusted,
    /// 键或字节不合格。
    Malformed,
    /// 删除请求：本端不做远程擦除。
    EraseForbidden,
    /// 这个位置上已经有一份不同的字节，本端不覆盖别人已经收下的分片。
    Conflict,
    /// 对端此刻存不进去。
    Unavailable,
}

impl Refusal {
    pub(crate) const fn code(self) -> u8 {
        match self {
            Self::Quota => 0,
            Self::Untrusted => 1,
            Self::Malformed => 2,
            Self::EraseForbidden => 3,
            Self::Unavailable => 4,
            Self::Conflict => 5,
        }
    }

    pub(crate) const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Quota),
            1 => Some(Self::Untrusted),
            2 => Some(Self::Malformed),
            3 => Some(Self::EraseForbidden),
            4 => Some(Self::Unavailable),
            5 => Some(Self::Conflict),
            _ => None,
        }
    }

    /// 给调用方看的一句话。
    #[must_use]
    pub const fn reason(self) -> &'static str {
        match self {
            Self::Quota => "the peer is at its shard quota",
            Self::Untrusted => "the peer does not trust this node",
            Self::Malformed => "the peer rejected the request as malformed",
            Self::EraseForbidden => "remote erase is forbidden (C-MSG-4)",
            Self::Unavailable => "the peer cannot store shards right now",
            Self::Conflict => "the peer already holds different bytes at that key",
        }
    }
}

/// 一台设备对一帧的签名。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ShardProof {
    /// 签名的设备。
    pub device: DeviceId,
    /// 覆盖 [`super::transcript`] 的签名。
    pub signature: [u8; super::SIGNATURE_LEN],
}
