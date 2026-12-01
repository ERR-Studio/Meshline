// SPDX-License-Identifier: GPL-3.0-or-later
//! 频道消息：所有者身份钥匙签名，频道密钥加密。

use alloc::vec::Vec;

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use meshline_core::IdentityId;

use crate::{
    error::{CryptoError, Result},
    identity::IdentityPublic,
    session::channel::NONCE_LEN,
    session::channel::id::ChannelId,
    session::channel::key::ChannelKey,
    wire::{Reader, Writer},
};

/// 一条频道消息。
#[derive(Clone, PartialEq, Eq)]
pub struct ChannelPost {
    channel: ChannelId,
    epoch: u32,
    counter: u64,
    nonce: [u8; NONCE_LEN],
    ciphertext: Vec<u8>,
    identity: IdentityId,
    signature: [u8; 64],
}

impl ChannelPost {
    /// 组装一条尚未签名的消息。
    pub(crate) fn unsigned(
        channel: ChannelId,
        epoch: u32,
        counter: u64,
        nonce: [u8; NONCE_LEN],
        ciphertext: Vec<u8>,
        identity: IdentityId,
    ) -> Self {
        Self {
            channel,
            epoch,
            counter,
            nonce,
            ciphertext,
            identity,
            signature: [0u8; 64],
        }
    }

    /// 写入所有者签名。
    pub(crate) fn set_signature(&mut self, signature: [u8; 64]) {
        self.signature = signature;
    }

    /// 待签名的规范编码。
    pub(crate) fn payload(&self) -> Result<Vec<u8>> {
        let mut writer = Writer::new();
        writer.u8(1);
        writer.raw(self.channel.as_bytes());
        writer.u32(self.epoch);
        writer.u64(self.counter);
        writer.raw(&self.nonce);
        writer.field(&self.ciphertext)?;
        writer.raw(self.identity.as_bytes());
        Ok(writer.finish())
    }

    /// 校验所有者签名。
    ///
    /// # Errors
    ///
    /// 签名不符或身份不符时返回错误。
    pub fn verify(&self, owner: &IdentityPublic) -> Result<()> {
        if self.identity != owner.id() {
            return Err(CryptoError::WrongIdentity);
        }
        owner.verify(&self.payload()?, &self.signature)
    }

    /// 用频道密钥解出正文。
    ///
    /// # Errors
    ///
    /// 密钥不符、纪元不符或密文被改动时返回错误。
    pub fn read(&self, owner: &IdentityPublic, key: &ChannelKey, epoch: u32) -> Result<Vec<u8>> {
        self.verify(owner)?;
        if self.epoch != epoch {
            return Err(CryptoError::GenerationMismatch {
                current: epoch,
                got: self.epoch,
            });
        }
        XChaCha20Poly1305::new(Key::from_slice(&key.to_bytes()))
            .decrypt(
                XNonce::from_slice(&self.nonce),
                Payload {
                    msg: &self.ciphertext,
                    aad: &post_associated(self.channel, self.epoch, self.counter),
                },
            )
            .map_err(|_| CryptoError::DecryptionFailed)
    }

    /// 所属频道。
    #[must_use]
    pub const fn channel(&self) -> ChannelId {
        self.channel
    }

    /// 序号。
    #[must_use]
    pub const fn counter(&self) -> u64 {
        self.counter
    }

    /// 线格式。
    ///
    /// # Errors
    ///
    /// 正文超过长度上限时返回错误。
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut bytes = self.payload()?;
        bytes.extend_from_slice(&self.signature);
        Ok(bytes)
    }

    /// 解析线格式。
    ///
    /// # Errors
    ///
    /// 版本未知或长度不足时返回错误。
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let mut reader = Reader::new(bytes);
        let version = reader.u8("post version")?;
        if version != 1 {
            return Err(CryptoError::UnknownVersion { version });
        }
        let channel = ChannelId::from_bytes(reader.array("channel")?);
        let epoch = reader.u32("epoch")?;
        let counter = reader.u64("counter")?;
        let nonce = reader.array("nonce")?;
        let ciphertext = reader.field("ciphertext")?.to_vec();
        let identity = IdentityId::from_bytes(reader.array("owner identity")?);
        let signature = reader.array("post signature")?;
        reader.finish()?;
        Ok(Self {
            channel,
            epoch,
            counter,
            nonce,
            ciphertext,
            identity,
            signature,
        })
    }
}

impl core::fmt::Debug for ChannelPost {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ChannelPost")
            .field("channel", &self.channel)
            .field("counter", &self.counter)
            .field("ciphertext_len", &self.ciphertext.len())
            .finish_non_exhaustive()
    }
}

pub(crate) fn post_associated(channel: ChannelId, epoch: u32, counter: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(44);
    out.extend_from_slice(channel.as_bytes());
    out.extend_from_slice(&epoch.to_be_bytes());
    out.extend_from_slice(&counter.to_be_bytes());
    out
}
