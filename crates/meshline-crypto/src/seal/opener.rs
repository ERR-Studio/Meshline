// SPDX-License-Identifier: GPL-3.0-or-later
//! 接收侧解封：核对标签、解开内容钥匙、还原内层。

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use zeroize::Zeroizing;

use crate::{
    agreement::SharedSecret,
    device::DeviceKeys,
    error::{CryptoError, Result},
    hash,
    identity::IdentityPublic,
    seal::{
        MetadataOpener, bucket,
        envelope::{self, SealedEnvelope},
        header::Header,
        helpers::{content_nonce, recipient_tag, wrap_key},
    },
};

/// 接收侧解封器。
pub struct Opener<'a> {
    identity: &'a IdentityPublic,
    device: &'a DeviceKeys,
    secret: &'a SharedSecret,
}

impl<'a> Opener<'a> {
    /// 绑定收件身份、设备与双方共享的秘密。
    #[must_use]
    pub const fn new(
        identity: &'a IdentityPublic,
        device: &'a DeviceKeys,
        secret: &'a SharedSecret,
    ) -> Self {
        Self {
            identity,
            device,
            secret,
        }
    }
}

impl MetadataOpener for Opener<'_> {
    fn open(&self, sealed: &[u8]) -> Result<SealedEnvelope> {
        let (header, header_len) = Header::decode(sealed)?;
        let expected_total = bucket::bucket_size(usize::from(header.bucket_class))
            .ok_or_else(|| CryptoError::malformed("unknown bucket class"))?;
        if sealed.len() != expected_total {
            return Err(CryptoError::DecryptionFailed);
        }
        // 标签按外层写的小时桶派生，收件人无需额外通道就能算出应得的值。
        let expected_tag = recipient_tag(self.secret, self.device.id(), header.timestamp_bucket);
        if !hash::ct_eq(&expected_tag, &header.tag) {
            return Err(CryptoError::DecryptionFailed);
        }
        let content_key = Zeroizing::new(
            XChaCha20Poly1305::new(Key::from_slice(&wrap_key(self.secret, &header.tag)))
                .decrypt(
                    XNonce::from_slice(&header.wrap_nonce),
                    Payload {
                        msg: &header.wrapped_key,
                        aad: &header.associated(),
                    },
                )
                .map_err(|_| CryptoError::DecryptionFailed)?,
        );
        let plaintext = XChaCha20Poly1305::new(Key::from_slice(content_key.as_slice()))
            .decrypt(
                XNonce::from_slice(&content_nonce(content_key.as_slice())),
                Payload {
                    msg: &sealed[header_len..],
                    aad: &header.associated(),
                },
            )
            .map_err(|_| CryptoError::DecryptionFailed)?;
        let inner = envelope::decode_inner(&plaintext, self.identity.id())?;
        Ok(SealedEnvelope::new(
            inner.fields,
            inner.device,
            inner.payload,
            inner.signature,
            inner.offset,
        ))
    }
}
