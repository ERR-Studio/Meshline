// SPDX-License-Identifier: GPL-3.0-or-later
//! 帧内载荷的小工具：长度前缀的字节串与定长大端整数。
//!
//! 节点的帧只有头字节是明文用途；帧里的名字、成员名单、记录都放在这里编码。读取越界一律报
//! `Malformed`，不猜：不可信字节不该被当成「差不多能用」。

use crate::error::NodeError;

/// 往缓冲里写一段长度前缀的字节串。
///
/// # Errors
///
/// 字节串超过 `u32` 能表达的长度时返回错误。
pub(crate) fn put_bytes(out: &mut Vec<u8>, bytes: &[u8]) -> Result<(), NodeError> {
    let len = u32::try_from(bytes.len()).map_err(|_| NodeError::Malformed {
        what: "a frame field is too large to encode",
    })?;
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(bytes);
    Ok(())
}

/// 一段字节串的游标读取器。
pub(crate) struct Reader<'a> {
    bytes: &'a [u8],
    cursor: usize,
}

impl<'a> Reader<'a> {
    /// 从一段字节开始读。
    pub(crate) const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, cursor: 0 }
    }

    /// 取一段定长字节。
    ///
    /// # Errors
    ///
    /// 剩下的字节不够时返回 [`NodeError::Malformed`]。
    pub(crate) fn take(&mut self, len: usize) -> Result<&'a [u8], NodeError> {
        let end = self.cursor.checked_add(len).ok_or(NodeError::Malformed {
            what: "a frame declares a length past the end of its bytes",
        })?;
        let slice = self
            .bytes
            .get(self.cursor..end)
            .ok_or(NodeError::Malformed {
                what: "a frame is shorter than its own length fields",
            })?;
        self.cursor = end;
        Ok(slice)
    }

    /// 取一段长度前缀的字节串。
    ///
    /// # Errors
    ///
    /// 长度字段或字节本身不够时返回 [`NodeError::Malformed`]。
    pub(crate) fn bytes(&mut self) -> Result<&'a [u8], NodeError> {
        let len = self.u32()? as usize;
        self.take(len)
    }

    /// 取一个 32 字节标识。
    ///
    /// # Errors
    ///
    /// 剩下的字节不够时返回 [`NodeError::Malformed`]。
    pub(crate) fn id(&mut self) -> Result<[u8; 32], NodeError> {
        self.take(32)?.try_into().map_err(|_| NodeError::Malformed {
            what: "a frame id is not 32 bytes wide",
        })
    }

    /// 取一个大端 `u32`。
    ///
    /// # Errors
    ///
    /// 剩下的字节不够时返回 [`NodeError::Malformed`]。
    pub(crate) fn u32(&mut self) -> Result<u32, NodeError> {
        let bytes: [u8; 4] = self.take(4)?.try_into().map_err(|_| NodeError::Malformed {
            what: "a frame integer is not four bytes wide",
        })?;
        Ok(u32::from_be_bytes(bytes))
    }

    /// 还剩多少字节没读。
    pub(crate) fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.cursor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_length_prefixed_string_round_trips() {
        let mut out = Vec::new();
        put_bytes(&mut out, b"team").expect("writes");
        put_bytes(&mut out, b"").expect("writes");
        let mut reader = Reader::new(&out);
        assert_eq!(reader.bytes().expect("reads"), b"team");
        assert_eq!(reader.bytes().expect("reads"), b"");
        assert_eq!(reader.remaining(), 0);
    }

    #[test]
    fn a_length_wider_than_the_frame_is_refused() {
        let mut out = Vec::new();
        put_bytes(&mut out, b"team").expect("writes");
        let mut reader = Reader::new(&out[..out.len() - 1]);
        assert!(reader.bytes().is_err());
    }
}
