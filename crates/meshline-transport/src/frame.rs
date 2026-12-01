// SPDX-License-Identifier: GPL-3.0-or-later
//! 帧编解码（规格「传输层」：通道承载的是定界后的密文帧）。
//!
//! 一帧 = 4 字节大端长度 + 载荷。编解码只看长度，**不解释**载荷内容：转发路径必须能搬运
//! 任意字节，规格 §6 要求中继只看到密文。这里不做压缩、不做字符集判断、不看载荷头。

/// 帧头的字节数。
pub const HEADER_LEN: usize = 4;

/// 编解码失败的原因。
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum FrameError {
    /// 载荷超过链路单帧上限。
    #[error("frame of {size} bytes exceeds the {limit}-byte limit")]
    TooLarge {
        /// 上限。
        limit: usize,
        /// 实际长度。
        size: usize,
    },
    /// 长度字段编码的长度超过上限，说明对端发来的字节不可信。
    #[error("framed length {declared} exceeds the {limit}-byte limit")]
    LengthOutOfRange {
        /// 声明的长度。
        declared: usize,
        /// 上限。
        limit: usize,
    },
}

/// 把一帧写成字节。
///
/// # Errors
///
/// 载荷超过 `limit` 时返回 [`FrameError::TooLarge`]，不会把超限帧放上线。
pub fn encode(payload: &[u8], limit: usize) -> Result<Vec<u8>, FrameError> {
    if payload.len() > limit {
        return Err(FrameError::TooLarge {
            limit,
            size: payload.len(),
        });
    }
    let mut out = Vec::with_capacity(HEADER_LEN + payload.len());
    out.extend_from_slice(&length_prefix(payload.len()));
    out.extend_from_slice(payload);
    Ok(out)
}

/// 一帧的 4 字节长度前缀。
#[must_use]
pub fn length_prefix(len: usize) -> [u8; HEADER_LEN] {
    u32::try_from(len).unwrap_or(u32::MAX).to_be_bytes()
}

/// 增量解码器：把收到的字节喂进来，按帧取出载荷。
///
/// 只保留未成帧的尾巴，因此内存上限是 `limit + HEADER_LEN`；声明的长度超限时立刻报错，
/// 不按不可信的长度去分配缓冲。
#[derive(Debug)]
pub struct Decoder {
    limit: usize,
    buffer: Vec<u8>,
}

impl Decoder {
    /// 按单帧上限建立解码器。
    #[must_use]
    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            buffer: Vec::with_capacity(HEADER_LEN),
        }
    }

    /// 喂入新收到的字节。
    pub fn feed(&mut self, bytes: &[u8]) {
        self.buffer.extend_from_slice(bytes);
    }

    /// 取出下一帧；数据不足时返回 `Ok(None)`。
    ///
    /// # Errors
    ///
    /// 长度前缀声明的大小超过上限时返回 [`FrameError::LengthOutOfRange`]。
    pub fn next_frame(&mut self) -> Result<Option<Vec<u8>>, FrameError> {
        if self.buffer.len() < HEADER_LEN {
            return Ok(None);
        }
        let mut prefix = [0u8; HEADER_LEN];
        prefix.copy_from_slice(&self.buffer[..HEADER_LEN]);
        let declared = u32::from_be_bytes(prefix) as usize;
        if declared > self.limit {
            return Err(FrameError::LengthOutOfRange {
                declared,
                limit: self.limit,
            });
        }
        let end = HEADER_LEN + declared;
        if self.buffer.len() < end {
            return Ok(None);
        }
        let payload = self.buffer[HEADER_LEN..end].to_vec();
        self.buffer.drain(..end);
        Ok(Some(payload))
    }

    /// 仍未成帧的字节数，用于背压判断。
    #[must_use]
    pub fn buffered(&self) -> usize {
        self.buffer.len()
    }
}

/// 把一条报文切成若干帧，每帧不超过 `mtu`。
///
/// # Errors
///
/// `mtu` 为 0 时返回 [`FrameError::TooLarge`]——零长度帧无法表达任何载荷。
pub fn fragment(message: &[u8], mtu: usize) -> Result<Vec<Vec<u8>>, FrameError> {
    if mtu == 0 {
        return Err(FrameError::TooLarge {
            limit: 0,
            size: message.len(),
        });
    }
    Ok(message.chunks(mtu).map(<[u8]>::to_vec).collect())
}

/// 把帧按顺序拼回原始报文。
#[must_use]
pub fn reassemble(frames: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::with_capacity(frames.iter().map(Vec::len).sum());
    for frame in frames {
        out.extend_from_slice(frame);
    }
    out
}

#[cfg(test)]
mod tests;
