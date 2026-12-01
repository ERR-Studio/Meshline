// SPDX-License-Identifier: GPL-3.0-or-later
//! 线格式读写：所有结构共用的最小编解码。
//!
//! 约定：整数一律大端定长；变长字段带 `u16` 长度前缀；每条解码器读完必须没有剩余字节
//! （[`Reader::finish`]），因此「往尾部追加一字节」这类改动一定被拒绝。

use alloc::vec::Vec;

use crate::{error::CryptoError, error::Result};

/// 顺序写出线格式字节。
pub(crate) struct Writer {
    buf: Vec<u8>,
}

impl Writer {
    /// 建立空缓冲。
    pub(crate) fn new() -> Self {
        Self { buf: Vec::new() }
    }

    /// 写一个字节。
    pub(crate) fn u8(&mut self, value: u8) {
        self.buf.push(value);
    }

    /// 写 `u16`。
    pub(crate) fn u16(&mut self, value: u16) {
        self.buf.extend_from_slice(&value.to_be_bytes());
    }

    /// 写 `u32`。
    pub(crate) fn u32(&mut self, value: u32) {
        self.buf.extend_from_slice(&value.to_be_bytes());
    }

    /// 写 `u64`。
    pub(crate) fn u64(&mut self, value: u64) {
        self.buf.extend_from_slice(&value.to_be_bytes());
    }

    /// 写一段定长字节。
    pub(crate) fn raw(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    /// 写一段带 `u16` 长度前缀的字节。
    ///
    /// # Errors
    ///
    /// 字节数超过 `u16::MAX` 时返回错误，而不是截断。
    pub(crate) fn field(&mut self, bytes: &[u8]) -> Result<()> {
        let len = u16::try_from(bytes.len())
            .map_err(|_| CryptoError::malformed("variable field longer than 65535 bytes"))?;
        self.u16(len);
        self.raw(bytes);
        Ok(())
    }

    /// 写一段带 `u32` 长度前缀的字节。
    ///
    /// # Errors
    ///
    /// 字节数超过 `u32::MAX` 时返回错误。
    pub(crate) fn field32(&mut self, bytes: &[u8]) -> Result<()> {
        let len = u32::try_from(bytes.len())
            .map_err(|_| CryptoError::malformed("variable field longer than 4 GiB"))?;
        self.u32(len);
        self.raw(bytes);
        Ok(())
    }

    /// 写一段交代长度上限的文本，超限时拒绝而不是截断。
    ///
    /// # Errors
    ///
    /// 文本字节数超过 `max` 时返回 [`CryptoError::TextTooLong`]。
    pub(crate) fn text(&mut self, text: &str, max: usize, name: &'static str) -> Result<()> {
        if text.len() > max {
            return Err(CryptoError::TextTooLong { field: name, max });
        }
        self.field(text.as_bytes())
    }

    /// 取走写好的字节。
    pub(crate) fn finish(self) -> Vec<u8> {
        self.buf
    }
}

/// 顺序读取线格式字节；任何越界都返回错误，不会 panic。
pub(crate) struct Reader<'a> {
    rest: &'a [u8],
}

impl<'a> Reader<'a> {
    /// 从一段字节开始读。
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        Self { rest: bytes }
    }

    fn take(&mut self, n: usize, what: &'static str) -> Result<&'a [u8]> {
        if self.rest.len() < n {
            return Err(CryptoError::malformed(what));
        }
        let (head, tail) = self.rest.split_at(n);
        self.rest = tail;
        Ok(head)
    }

    /// 读一个字节。
    pub(crate) fn u8(&mut self, what: &'static str) -> Result<u8> {
        Ok(self.take(1, what)?[0])
    }

    /// 读 `u16`。
    pub(crate) fn u16(&mut self, what: &'static str) -> Result<u16> {
        let bytes = self.take(2, what)?;
        Ok(u16::from_be_bytes([bytes[0], bytes[1]]))
    }

    /// 读 `u32`。
    pub(crate) fn u32(&mut self, what: &'static str) -> Result<u32> {
        let mut out = [0u8; 4];
        out.copy_from_slice(self.take(4, what)?);
        Ok(u32::from_be_bytes(out))
    }

    /// 读 `u64`。
    pub(crate) fn u64(&mut self, what: &'static str) -> Result<u64> {
        let mut out = [0u8; 8];
        out.copy_from_slice(self.take(8, what)?);
        Ok(u64::from_be_bytes(out))
    }

    /// 读 `n` 个字节。
    pub(crate) fn bytes(&mut self, n: usize, what: &'static str) -> Result<&'a [u8]> {
        self.take(n, what)
    }

    /// 读一段定长数组。
    pub(crate) fn array<const N: usize>(&mut self, what: &'static str) -> Result<[u8; N]> {
        let mut out = [0u8; N];
        out.copy_from_slice(self.take(N, what)?);
        Ok(out)
    }

    /// 读一段带 `u32` 长度前缀的字节。
    pub(crate) fn field32(&mut self, what: &'static str) -> Result<&'a [u8]> {
        let len = self.u32(what)?;
        self.take(
            usize::try_from(len).map_err(|_| CryptoError::malformed(what))?,
            what,
        )
    }

    /// 读一段带 `u16` 长度前缀的字节。
    pub(crate) fn field(&mut self, what: &'static str) -> Result<&'a [u8]> {
        let len = usize::from(self.u16(what)?);
        self.take(len, what)
    }

    /// 读一段交代长度上限的 UTF-8 文本。
    pub(crate) fn text(&mut self, max: usize, name: &'static str) -> Result<&'a str> {
        let bytes = self.field(name)?;
        if bytes.len() > max {
            return Err(CryptoError::TextTooLong { field: name, max });
        }
        core::str::from_utf8(bytes).map_err(|_| CryptoError::malformed("text is not valid utf-8"))
    }

    /// 取走剩余的全部字节。
    pub(crate) fn remaining(&mut self) -> &'a [u8] {
        let rest = self.rest;
        self.rest = &[];
        rest
    }

    /// 确认没有剩余字节，避免尾部追加的数据被静默忽略。
    pub(crate) fn finish(&self) -> Result<()> {
        if self.rest.is_empty() {
            Ok(())
        } else {
            Err(CryptoError::malformed("trailing bytes after structure"))
        }
    }
}
