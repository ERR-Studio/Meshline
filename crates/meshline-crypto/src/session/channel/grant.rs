// SPDX-License-Identifier: GPL-3.0-or-later
//! 所有者签名的分发信封：把频道密钥包进订阅者设备的协商公钥。
//!
//! 密钥不经过任何服务器（C-CONV-4）：封装在本地完成，信封由所有者身份钥匙签名，
//! 订阅者用自己设备的私钥解封。

use alloc::vec::Vec;

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use meshline_core::{DeviceId, IdentityId};

use crate::{
    agreement::{AgreementCiphertext, KeyAgreement, SharedSecret},
    device::descriptor::DeviceDescriptor,
    device::keys::DeviceKeys,
    error::{CryptoError, Result},
    hash,
    identity::IdentityPublic,
    session::channel::NONCE_LEN,
    session::channel::id::ChannelId,
    session::channel::key::ChannelKey,
    wire::{Reader, Writer},
};

/// 所有者签名的分发信封。
#[derive(Clone, PartialEq, Eq)]
pub struct ChannelGrant {
    channel: ChannelId,
    epoch: u32,
    subscriber: DeviceDescriptor,
    identity: IdentityId,
    ciphertext: AgreementCiphertext,
    nonce: [u8; NONCE_LEN],
    wrapped: Vec<u8>,
    signature: [u8; 64],
}

impl ChannelGrant {
    /// 组装一份尚未签名的信封。
    pub(crate) fn unsigned(
        channel: ChannelId,
        epoch: u32,
        subscriber: DeviceDescriptor,
        identity: IdentityId,
        ciphertext: AgreementCiphertext,
        nonce: [u8; NONCE_LEN],
        wrapped: Vec<u8>,
    ) -> Self {
        Self {
            channel,
            epoch,
            subscriber,
            identity,
            ciphertext,
            nonce,
            wrapped,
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
        writer.raw(self.subscriber.signing_bytes());
        writer.raw(self.subscriber.agreement_bytes());
        writer.raw(self.subscriber.kem_digest_bytes());
        writer.raw(self.identity.as_bytes());
        writer.field(&self.ciphertext.to_bytes())?;
        writer.raw(&self.nonce);
        writer.field(&self.wrapped)?;
        Ok(writer.finish())
    }

    /// 校验所有者签名与内部绑定。
    ///
    /// # Errors
    ///
    /// 签名不符返回 [`CryptoError::InvalidSignature`]；身份不符返回
    /// [`CryptoError::WrongIdentity`]。
    pub fn verify(&self, owner: &IdentityPublic) -> Result<()> {
        if self.identity != owner.id() {
            return Err(CryptoError::WrongIdentity);
        }
        owner.verify(&self.payload()?, &self.signature)
    }

    /// 订阅者用自己的设备钥匙打开信封，取回频道密钥。
    ///
    /// # Errors
    ///
    /// 信封不是发给本设备的、协商失败或密文被改动时返回错误。
    pub fn open(
        &self,
        subscriber_device: &DeviceKeys,
        owner: &IdentityPublic,
    ) -> Result<ChannelKey> {
        self.verify(owner)?;
        if self.subscriber.id() != subscriber_device.id() {
            return Err(CryptoError::IdentityMismatch {
                what: "grant is addressed to another device",
            });
        }
        let transcript = grant_transcript(self.channel, self.epoch, self.subscriber.id());
        let shared = subscriber_device.decapsulate(&self.ciphertext, &transcript)?;
        let wrap_key = wrap_key(&shared, self.channel, self.epoch, self.subscriber.id());
        let plaintext = XChaCha20Poly1305::new(Key::from_slice(wrap_key.as_slice()))
            .decrypt(
                XNonce::from_slice(&self.nonce),
                Payload {
                    msg: &self.wrapped,
                    aad: &transcript,
                },
            )
            .map_err(|_| CryptoError::DecryptionFailed)?;
        let mut key = [0u8; 32];
        if plaintext.len() != key.len() {
            return Err(CryptoError::DecryptionFailed);
        }
        key.copy_from_slice(&plaintext);
        Ok(ChannelKey(key))
    }

    /// 所属频道。
    #[must_use]
    pub const fn channel(&self) -> ChannelId {
        self.channel
    }

    /// 纪元号。
    #[must_use]
    pub const fn epoch(&self) -> u32 {
        self.epoch
    }

    /// 线格式。
    ///
    /// # Errors
    ///
    /// 内层结构超过长度上限时返回错误。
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
        let version = reader.u8("grant version")?;
        if version != 1 {
            return Err(CryptoError::UnknownVersion { version });
        }
        let channel = ChannelId::from_bytes(reader.array("channel")?);
        let epoch = reader.u32("epoch")?;
        let signing = reader.array("subscriber signing key")?;
        let agreement = reader.array("subscriber agreement key")?;
        let kem = reader.array("subscriber kem digest")?;
        let identity = IdentityId::from_bytes(reader.array("owner identity")?);
        let ciphertext = AgreementCiphertext::from_bytes(reader.field("agreement ciphertext")?)?;
        let nonce = reader.array("nonce")?;
        let wrapped = reader.field("wrapped key")?.to_vec();
        let signature = reader.array("grant signature")?;
        reader.finish()?;
        Ok(Self {
            channel,
            epoch,
            subscriber: DeviceDescriptor::from_bytes(signing, agreement, kem),
            identity,
            ciphertext,
            nonce,
            wrapped,
            signature,
        })
    }
}

impl core::fmt::Debug for ChannelGrant {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ChannelGrant")
            .field("channel", &self.channel)
            .field("epoch", &self.epoch)
            .field("subscriber", &self.subscriber.id())
            .finish_non_exhaustive()
    }
}

pub(crate) fn grant_transcript(channel: ChannelId, epoch: u32, subscriber: DeviceId) -> Vec<u8> {
    hash::digest(
        "meshline.channel.grant.v1",
        &[
            channel.as_bytes(),
            &epoch.to_be_bytes(),
            subscriber.as_bytes(),
        ],
    )
    .as_bytes()
    .to_vec()
}

pub(crate) fn wrap_key(
    shared: &SharedSecret,
    channel: ChannelId,
    epoch: u32,
    subscriber: DeviceId,
) -> [u8; 32] {
    *hash::digest(
        "meshline.channel.wrap.v1",
        &[
            shared.as_bytes(),
            channel.as_bytes(),
            &epoch.to_be_bytes(),
            subscriber.as_bytes(),
        ],
    )
    .as_bytes()
}
