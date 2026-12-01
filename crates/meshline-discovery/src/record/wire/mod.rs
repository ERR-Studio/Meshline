// SPDX-License-Identifier: GPL-3.0-or-later
//! 记录与 bootstrap 版本共用的确定性二进制编码。
//!
//! 只提供定长大端整数与长度前缀字节串：同一份结构永远编成同一串字节，因此签名覆盖的比特
//! 与线格式上的比特是同一批。读取侧每个长度都做边界检查，越界返回错误而不是 panic。

use crate::DiscoveryError;

/// 编码器。
#[derive(Default)]
pub struct Writer {
    buffer: Vec<u8>,
}

impl Writer {
    /// 空编码器。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 写一个字节。
    pub fn u8(&mut self, value: u8) -> &mut Self {
        self.buffer.push(value);
        self
    }

    /// 写一个 32 位整数。
    pub fn u32(&mut self, value: u32) -> &mut Self {
        self.buffer.extend_from_slice(&value.to_be_bytes());
        self
    }

    /// 写一个 64 位整数。
    pub fn u64(&mut self, value: u64) -> &mut Self {
        self.buffer.extend_from_slice(&value.to_be_bytes());
        self
    }

    /// 写一段带 16 位长度前缀的字节。
    ///
    /// # Errors
    ///
    /// 超过 65535 字节时返回 [`DiscoveryError::Malformed`]。
    pub fn bytes(&mut self, value: &[u8]) -> Result<&mut Self, DiscoveryError> {
        let len = u16::try_from(value.len()).map_err(|_| DiscoveryError::Malformed {
            reason: "field exceeds 65535 bytes",
        })?;
        self.buffer.extend_from_slice(&len.to_be_bytes());
        self.buffer.extend_from_slice(value);
        Ok(self)
    }

    /// 写一段带 32 位长度前缀的字节（用于可以更大的不透明负载）。
    ///
    /// # Errors
    ///
    /// 超过 4 GiB 时返回错误（在实践中这意味着调用方给出了荒谬的输入）。
    pub fn blob(&mut self, value: &[u8]) -> Result<&mut Self, DiscoveryError> {
        let len = u32::try_from(value.len()).map_err(|_| DiscoveryError::Malformed {
            reason: "field exceeds 4 GiB",
        })?;
        self.buffer.extend_from_slice(&len.to_be_bytes());
        self.buffer.extend_from_slice(value);
        Ok(self)
    }

    /// 取出字节。
    #[must_use]
    pub fn finish(self) -> Vec<u8> {
        self.buffer
    }
}

/// 解码器。
pub struct Reader<'a> {
    buffer: &'a [u8],
    position: usize,
}

impl<'a> Reader<'a> {
    /// 在一段字节上读。
    #[must_use]
    pub fn new(buffer: &'a [u8]) -> Self {
        Self {
            buffer,
            position: 0,
        }
    }

    /// 还剩多少字节。
    #[must_use]
    pub fn remaining(&self) -> usize {
        self.buffer.len().saturating_sub(self.position)
    }

    /// 读一个字节。
    ///
    /// # Errors
    ///
    /// 字节不够时返回 [`DiscoveryError::Malformed`]。
    pub fn u8(&mut self) -> Result<u8, DiscoveryError> {
        Ok(self.take(1)?[0])
    }

    /// 读一个 32 位整数。
    ///
    /// # Errors
    ///
    /// 字节不够时返回错误。
    pub fn u32(&mut self) -> Result<u32, DiscoveryError> {
        let bytes = self.take(4)?;
        Ok(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    /// 读一个 64 位整数。
    ///
    /// # Errors
    ///
    /// 字节不够时返回错误。
    pub fn u64(&mut self) -> Result<u64, DiscoveryError> {
        let mut out = [0u8; 8];
        out.copy_from_slice(self.take(8)?);
        Ok(u64::from_be_bytes(out))
    }

    /// 读一段带 16 位长度前缀的字节。
    ///
    /// # Errors
    ///
    /// 长度超出剩余字节时返回错误。
    pub fn bytes(&mut self) -> Result<&'a [u8], DiscoveryError> {
        let header = self.take(2)?;
        let len = usize::from(u16::from_be_bytes([header[0], header[1]]));
        self.take(len)
    }

    /// 读一段带 32 位长度前缀的字节。
    ///
    /// # Errors
    ///
    /// 长度超出剩余字节时返回错误。
    pub fn blob(&mut self) -> Result<&'a [u8], DiscoveryError> {
        let len = self.u32()? as usize;
        self.take(len)
    }

    /// 要求输入已经读完。
    ///
    /// # Errors
    ///
    /// 还有尾巴时返回错误：多出来的字节说明编码不唯一。
    pub fn finish(self) -> Result<(), DiscoveryError> {
        if self.remaining() == 0 {
            Ok(())
        } else {
            Err(DiscoveryError::Malformed {
                reason: "trailing bytes after a complete value",
            })
        }
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], DiscoveryError> {
        let end = self
            .position
            .checked_add(len)
            .ok_or(DiscoveryError::Malformed {
                reason: "length overflow",
            })?;
        if end > self.buffer.len() {
            return Err(DiscoveryError::Malformed {
                reason: "field runs past the end of the input",
            });
        }
        let slice = &self.buffer[self.position..end];
        self.position = end;
        Ok(slice)
    }
}

#[cfg(test)]
mod tests;
