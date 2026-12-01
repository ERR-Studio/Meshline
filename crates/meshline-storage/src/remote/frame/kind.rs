// SPDX-License-Identifier: GPL-3.0-or-later
//! 用途码、拒绝理由、分段描述与签名。

use meshline_core::DeviceId;

/// 放一片（整片一帧）。
pub const KIND_PUT: u8 = 1;
/// 取一片（整片一帧）。
pub const KIND_GET: u8 = 2;
/// 删一片。协议保留这个用途，只为让对端能明确拒绝它（`C-MSG-4`）。
pub const KIND_DELETE: u8 = 3;
/// 已经收下。`durable` 说明**这一片此刻是否落在活得过重启的仓库里**。
pub const KIND_STORED: u8 = 4;
/// 这就是那一片。
pub const KIND_BYTES: u8 = 5;
/// 没有这一片。
pub const KIND_ABSENT: u8 = 6;
/// 拒绝（配额、身份、越权）。
pub const KIND_REFUSED: u8 = 7;
/// 本端存的那一片已经坏了。
pub const KIND_CORRUPT: u8 = 8;
/// 放一片的一段。
pub const KIND_PUT_CHUNK: u8 = 9;
/// 这就是那一片的一段。
pub const KIND_CHUNK: u8 = 10;
/// 分段都到齐了，请核对并落盘。
pub const KIND_COMMIT: u8 = 11;
/// 取一片的一段。
pub const KIND_GET_CHUNK: u8 = 12;

/// 一次分段传输的描述：第几段、一共几段、整片多少字节。
///
/// 三个数都在签名覆盖的范围里，所以对端不能把「第 2 段」改签成「第 3 段」，也不能让整片
/// 长度在传输中途变卦。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ChunkMeta {
    /// 这一段在整片里的序号，从 0 开始。
    pub index: u16,
    /// 整片一共切成了几段。
    pub count: u16,
    /// 整片（不是这一段）的字节数。
    pub total: u32,
}

impl ChunkMeta {
    /// 线上宽度：段号 2 + 段数 2 + 整片长度 4。
    pub const LEN: usize = 8;

    /// 构造一份分段描述。
    #[must_use]
    pub const fn new(index: u16, count: u16, total: u32) -> Self {
        Self {
            index,
            count,
            total,
        }
    }

    /// 转写成定长字节。
    #[must_use]
    pub fn to_bytes(self) -> [u8; Self::LEN] {
        let mut out = [0_u8; Self::LEN];
        out[..2].copy_from_slice(&self.index.to_be_bytes());
        out[2..4].copy_from_slice(&self.count.to_be_bytes());
        out[4..].copy_from_slice(&self.total.to_be_bytes());
        out
    }

    /// 由定长字节还原。字节来源不受信，这里只负责持有。
    #[must_use]
    pub fn from_bytes(bytes: [u8; Self::LEN]) -> Self {
        Self {
            index: u16::from_be_bytes([bytes[0], bytes[1]]),
            count: u16::from_be_bytes([bytes[2], bytes[3]]),
            total: u32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
        }
    }

    /// 描述本身是否自洽：至少一段，序号落在段数之内。
    #[must_use]
    pub const fn is_consistent(self) -> bool {
        self.count >= 1 && self.index < self.count
    }
}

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
