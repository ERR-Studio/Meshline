//! 元数据封装：sealed sender、每条消息一把内容钥匙、定长分桶、粗化时间、按标签寻址收件人。
//!
//! 转发节点（中继、存储、旁观者）能看到的只有：版本、长度档位、8 字节收件人标签、一次性
//! 封装、包裹好的内容钥匙与 5 分钟粒度的时间桶。发送方身份、收件人身份、精确时间与正文都在
//! 内层，用一次性内容钥匙加密（规格 C-SEC-2、C-SEC-7）。
//!
//! 发送方认证在内层完成：[`SealedEnvelope::authenticate`] 用联系人里保存的设备公钥校验内层
//! 签名。sealed sender 的代价是——封装本身谁都能做，收件人必须靠这层签名、而不是靠外层来
//! 确认「谁发的」。

use alloc::vec::Vec;

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use zeroize::Zeroizing;

use crate::{
    agreement::KeyAgreement,
    device::{DeviceKeys, DevicePublicKeys},
    error::{CryptoError, Result},
    hash,
    identity::IdentityPublic,
    seed::random,
};

pub mod bucket;
pub mod envelope;

pub use envelope::{EnvelopeFields, SealedEnvelope, payload_capacity};

/// 外层格式版本。
pub const SEAL_VERSION: u8 = 1;

/// 一次性协商封装的线格式长度（X25519 临时公钥 + ML-KEM 密文）。
pub const AGREEMENT_CIPHERTEXT_LEN: usize =
    crate::agreement::X25519_LEN + crate::agreement::KEM_CIPHERTEXT_LEN;

/// 包裹内容钥匙所用随机数的长度。
pub const WRAP_NONCE_LEN: usize = 24;

/// 包裹后的内容钥匙长度（32 字节钥匙 + 16 字节 AEAD 标签）。
pub const WRAPPED_KEY_LEN: usize = 32 + 16;

/// 封装侧：把信封字段与正文封成一段定长密文。
pub trait MetadataSealer: Send + Sync {
    /// 封装一条信封。
    ///
    /// # Errors
    ///
    /// 内容超过最大档位、协商失败或随机源不可用时返回错误；不得返回部分明文作为回退。
    fn seal(&self, fields: &EnvelopeFields, payload: &[u8]) -> Result<Vec<u8>>;
}

/// 解封侧：只有持有收件设备密钥的一方能调用。
pub trait MetadataOpener: Send + Sync {
    /// 解开一段封好的信封。
    ///
    /// # Errors
    ///
    /// 不是发给本设备的、被截断或被改动的数据一律返回 [`CryptoError::DecryptionFailed`]。
    fn open(&self, sealed: &[u8]) -> Result<SealedEnvelope>;
}

/// 发送侧封装器。
pub struct Sealer<'a> {
    identity: &'a IdentityPublic,
    device: &'a DeviceKeys,
    recipient_identity: &'a IdentityPublic,
    recipient: &'a DevicePublicKeys,
}

impl<'a> Sealer<'a> {
    /// 绑定发送方身份、发送设备、收件身份与收件设备。
    #[must_use]
    pub const fn new(
        identity: &'a IdentityPublic,
        device: &'a DeviceKeys,
        recipient_identity: &'a IdentityPublic,
        recipient: &'a DevicePublicKeys,
    ) -> Self {
        Self {
            identity,
            device,
            recipient_identity,
            recipient,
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
        let inner = envelope::encode_inner(
            fields.sender,
            self.device.id(),
            fields.sent_at_ms,
            payload,
            &signature,
        )?;
        let (bucket_class, total) = bucket::bucket_for(envelope::HEADER_LEN + inner.len() + 16)?;
        let timestamp_bucket = bucket::timestamp_bucket(fields.sent_at_ms);
        let transcript = bind_transcript(self.recipient.id(), timestamp_bucket, bucket_class as u8);
        let (agreement, shared) = self
            .device
            .encapsulate(&self.recipient.agreement_public(), &transcript)?;
        let tag = recipient_tag(&shared, self.recipient.id());
        let wrap_key = hash::digest("meshline.seal.wrap.v1", &[shared.as_bytes(), &tag]);
        let content_key = Zeroizing::new(random::<32>()?);
        let wrap_nonce = random::<WRAP_NONCE_LEN>()?;
        let mut header = envelope::Header {
            bucket_class: bucket_class as u8,
            tag,
            agreement,
            wrap_nonce,
            wrapped_key: Vec::new(),
            timestamp_bucket,
        };
        header.wrapped_key = XChaCha20Poly1305::new(Key::from_slice(wrap_key.as_bytes()))
            .encrypt(
                XNonce::from_slice(&wrap_nonce),
                Payload {
                    msg: content_key.as_slice(),
                    aad: &header.associated(),
                },
            )
            .map_err(|_| CryptoError::DecryptionFailed)?;
        let mut plaintext = inner;
        plaintext.resize(total - envelope::HEADER_LEN - 16, 0);
        let content_nonce = content_nonce(content_key.as_slice());
        let ciphertext = XChaCha20Poly1305::new(Key::from_slice(content_key.as_slice()))
            .encrypt(
                XNonce::from_slice(&content_nonce),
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

/// 接收侧解封器。
pub struct Opener<'a> {
    identity: &'a IdentityPublic,
    device: &'a DeviceKeys,
}

impl<'a> Opener<'a> {
    /// 绑定收件身份与设备。
    #[must_use]
    pub const fn new(identity: &'a IdentityPublic, device: &'a DeviceKeys) -> Self {
        Self { identity, device }
    }
}

impl MetadataOpener for Opener<'_> {
    fn open(&self, sealed: &[u8]) -> Result<SealedEnvelope> {
        let (header, header_len) = envelope::Header::decode(sealed)?;
        let expected_total = bucket::bucket_size(usize::from(header.bucket_class))
            .ok_or_else(|| CryptoError::malformed("unknown bucket class"))?;
        if sealed.len() != expected_total {
            return Err(CryptoError::DecryptionFailed);
        }
        let transcript = bind_transcript(
            self.device.id(),
            header.timestamp_bucket,
            header.bucket_class,
        );
        let shared = self.device.decapsulate(&header.agreement, &transcript)?;
        if !hash::ct_eq(&recipient_tag(&shared, self.device.id()), &header.tag) {
            return Err(CryptoError::DecryptionFailed);
        }
        let wrap_key = hash::digest("meshline.seal.wrap.v1", &[shared.as_bytes(), &header.tag]);
        let content_key = XChaCha20Poly1305::new(Key::from_slice(wrap_key.as_bytes()))
            .decrypt(
                XNonce::from_slice(&header.wrap_nonce),
                Payload {
                    msg: &header.wrapped_key,
                    aad: &header.associated(),
                },
            )
            .map_err(|_| CryptoError::DecryptionFailed)?;
        let content_key = Zeroizing::new(content_key);
        let content_nonce = content_nonce(content_key.as_slice());
        let plaintext = XChaCha20Poly1305::new(Key::from_slice(content_key.as_slice()))
            .decrypt(
                XNonce::from_slice(&content_nonce),
                Payload {
                    msg: &sealed[header_len..],
                    aad: &header.associated(),
                },
            )
            .map_err(|_| CryptoError::DecryptionFailed)?;
        let (fields, device, payload, signature) =
            envelope::decode_inner(&plaintext, self.identity.id())?;
        Ok(SealedEnvelope::new(fields, device, payload, signature))
    }
}

fn bind_transcript(
    recipient_device: meshline_core::DeviceId,
    timestamp_bucket: u32,
    class: u8,
) -> Vec<u8> {
    hash::digest(
        "meshline.seal.bind.v1",
        &[
            recipient_device.as_bytes(),
            &timestamp_bucket.to_be_bytes(),
            &[class],
        ],
    )
    .as_bytes()
    .to_vec()
}

fn recipient_tag(
    shared: &crate::agreement::SharedSecret,
    recipient_device: meshline_core::DeviceId,
) -> [u8; 8] {
    hash::digest8(
        "meshline.seal.tag.v1",
        &[shared.as_bytes(), recipient_device.as_bytes()],
    )
}

fn content_nonce(content_key: &[u8]) -> [u8; 24] {
    let digest = hash::digest("meshline.seal.content.nonce.v1", &[content_key]);
    let mut nonce = [0u8; 24];
    nonce.copy_from_slice(&digest.as_bytes()[..24]);
    nonce
}
