// SPDX-License-Identifier: GPL-3.0-or-later
//! 会话报文：代次 + 计数器 + 随机数 + 密文。
//!
//! 代次与计数器都写进 AEAD 的附加数据，改一个字节就解不开；接收端还要求计数器正好是
//! 期待的下一个值，因此重放与丢包不会被静默接受。

use alloc::vec::Vec;

use crate::{
    error::{CryptoError, Result},
    wire::{Reader, Writer},
};

/// 报文格式版本。
pub const MESSAGE_VERSION: u8 = 1;

/// XChaCha20-Poly1305 的随机数宽度。
pub const NONCE_LEN: usize = 24;

/// 一条会话报文。
#[derive(Clone, PartialEq, Eq)]
pub struct SessionMessage {
    generation: u32,
    counter: u64,
    nonce: [u8; NONCE_LEN],
    ciphertext: Vec<u8>,
}

impl SessionMessage {
    /// 由发送链组装一条报文。
    pub(crate) fn new(
        generation: u32,
        counter: u64,
        nonce: [u8; NONCE_LEN],
        ciphertext: Vec<u8>,
    ) -> Self {
        Self {
            generation,
            counter,
            nonce,
            ciphertext,
        }
    }

    /// 报文所属代次。
    #[must_use]
    pub const fn generation(&self) -> u32 {
        self.generation
    }

    /// 报文计数器。
    #[must_use]
    pub const fn counter(&self) -> u64 {
        self.counter
    }

    /// 随机数。
    #[must_use]
    pub const fn nonce(&self) -> &[u8; NONCE_LEN] {
        &self.nonce
    }

    /// 密文。
    #[must_use]
    pub fn ciphertext(&self) -> &[u8] {
        &self.ciphertext
    }

    /// 线格式。
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut writer = Writer::new();
        writer.u8(MESSAGE_VERSION);
        writer.u32(self.generation);
        writer.u64(self.counter);
        writer.raw(&self.nonce);
        writer.raw(&self.ciphertext);
        writer.finish()
    }

    /// 解析线格式。
    ///
    /// # Errors
    ///
    /// 版本未知、长度不足（少于 AEAD 标签宽度）时返回错误。
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let mut reader = Reader::new(bytes);
        let version = reader.u8("message version")?;
        if version != MESSAGE_VERSION {
            return Err(CryptoError::UnknownVersion { version });
        }
        let generation = reader.u32("generation")?;
        let counter = reader.u64("counter")?;
        let nonce = reader.array("nonce")?;
        let ciphertext = reader.remaining().to_vec();
        reader.finish()?;
        Ok(Self {
            generation,
            counter,
            nonce,
            ciphertext,
        })
    }
}

impl core::fmt::Debug for SessionMessage {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SessionMessage")
            .field("generation", &self.generation)
            .field("counter", &self.counter)
            .field("ciphertext_len", &self.ciphertext.len())
            .finish_non_exhaustive()
    }
}

/// AEAD 附加数据：代次、计数器与方向标签。
pub(crate) fn associated_data(generation: u32, counter: u64, tag: u8) -> Vec<u8> {
    let mut out = Vec::with_capacity(13);
    out.extend_from_slice(&generation.to_be_bytes());
    out.extend_from_slice(&counter.to_be_bytes());
    out.push(tag);
    out
}
