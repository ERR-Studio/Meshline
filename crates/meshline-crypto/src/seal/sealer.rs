// SPDX-License-Identifier: GPL-3.0-or-later
//! 发送侧封装：内层签名、内容钥匙、定长填充。

use alloc::vec::Vec;

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use zeroize::Zeroizing;

use crate::{
    agreement::SharedSecret,
    device::{DeviceKeys, DevicePublicKeys},
    error::{CryptoError, Result},
    identity::IdentityPublic,
    seal::{
        MetadataSealer, WRAP_NONCE_LEN, bucket,
        envelope::{self, EnvelopeFields},
        header::Header,
        helpers::{content_nonce, random_fill, recipient_tag, wrap_key},
    },
    seed::random,
};

/// 发送侧封装器。
pub struct Sealer<'a> {
    identity: &'a IdentityPublic,
    device: &'a DeviceKeys,
    recipient_identity: &'a IdentityPublic,
    recipient: &'a DevicePublicKeys,
    secret: &'a SharedSecret,
}

impl<'a> Sealer<'a> {
    /// 绑定发送方身份、发送设备、收件身份、收件设备与双方共享的秘密。
    #[must_use]
    pub const fn new(
        identity: &'a IdentityPublic,
        device: &'a DeviceKeys,
        recipient_identity: &'a IdentityPublic,
        recipient: &'a DevicePublicKeys,
        secret: &'a SharedSecret,
    ) -> Self {
        Self {
            identity,
            device,
            recipient_identity,
            recipient,
            secret,
        }
    }
}

impl MetadataSealer for Sealer<'_> {
    fn seal(&self, fields: &EnvelopeFields, payload: &[u8]) -> Result<Vec<u8>> {
        if fields.sender != self.identity.id() {
            return Err(CryptoError::WrongIdentity);
        }
        if fields.recipient != self.recipient_identity.id() {
            return Err(CryptoError::WrongIdentity);
        }
        let signature = self.device.sign_challenge(&envelope::inner_signing_input(
            fields.sender,
            self.device.id(),
            fields.recipient,
            fields.sent_at_ms,
            payload,
        ));
        // ADR-0009 §2：正文在填充区内随机偏移 0–64 B，偏移长度写在内层。
        let offset = random::<1>()?[0] % (envelope::MAX_PAYLOAD_OFFSET + 1);
        let gap: [u8; envelope::MAX_PAYLOAD_OFFSET as usize] = random()?;
        let inner = envelope::encode_inner(
            fields.sender,
            self.device.id(),
            fields.sent_at_ms,
            payload,
            &signature,
            offset,
            &gap[..usize::from(offset)],
        )?;
        // 档位只由正文长度决定，不随本次随机偏移变化：同一长度永远同一外层长度。
        let (bucket_class, total) = envelope::bucket_for_payload(payload.len())?;
        let hour = bucket::timestamp_bucket(fields.sent_at_ms);
        let tag = recipient_tag(self.secret, self.recipient.id(), hour);
        let mut header = Header {
            bucket_class: bucket_class as u8,
            tag,
            timestamp_bucket: hour,
            wrap_nonce: random::<WRAP_NONCE_LEN>()?,
            wrapped_key: Vec::new(),
        };
        let content_key = Zeroizing::new(random::<32>()?);
        header.wrapped_key = XChaCha20Poly1305::new(Key::from_slice(&wrap_key(self.secret, &tag)))
            .encrypt(
                XNonce::from_slice(&header.wrap_nonce),
                Payload {
                    msg: content_key.as_slice(),
                    aad: &header.associated(),
                },
            )
            .map_err(|_| CryptoError::DecryptionFailed)?;
        let mut plaintext = inner;
        // 填充来自 CSPRNG，不是零：零填充能被压缩或模式分析还原出真实长度（ADR-0009 §2）。
        plaintext.extend_from_slice(&random_fill(
            total - envelope::HEADER_LEN - 16 - plaintext.len(),
        )?);
        let ciphertext = XChaCha20Poly1305::new(Key::from_slice(content_key.as_slice()))
            .encrypt(
                XNonce::from_slice(&content_nonce(content_key.as_slice())),
                Payload {
                    msg: &plaintext,
                    aad: &header.associated(),
                },
            )
            .map_err(|_| CryptoError::DecryptionFailed)?;
        let mut sealed = header.encode();
        sealed.extend_from_slice(&ciphertext);
        Ok(sealed)
    }
}
