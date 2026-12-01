//! 设备授权记录：主密钥签名的「这台设备可以用这个身份收发」。
//!
//! 记录把身份、设备描述、标签、签发时间、随机数与单调序号绑成一个整体并签名。
//! ADR-0006 规定每条授权只有 90 天有效期：吊销无法及时送达对端时，最长暴露窗口就是这个
//! 有效期，所以校验方必须按时间判断它是否仍然有效（[`DeviceAuthorization::is_valid_at`]）。
//!
//! 校验方（[`crate::device::DeviceRegistry`]）还要求序号严格递增、随机数未用过，因此同一份
//! 记录重放、或旧记录被拿出来顶替新记录都会失败（规格 C-DEV-1）。

use alloc::borrow::ToOwned;
use alloc::string::String;
use alloc::vec::Vec;

#[cfg(feature = "std")]
use crate::seed::random;
use meshline_core::{DeviceId, IdentityId};

use crate::{
    device::descriptor::DeviceDescriptor,
    error::{CryptoError, Result},
    hash,
    identity::{Identity, IdentityPublic},
    wire::{Reader, Writer},
};

/// 所有签名记录的线格式版本。
pub(crate) const RECORD_VERSION: u8 = 1;

/// 设备标签的字节上限。
pub const MAX_LABEL: usize = 64;

/// 授权记录的随机数宽度。
pub const NONCE_LEN: usize = 16;

/// 设备授权的有效期：90 天（ADR-0006）。
pub const AUTHORIZATION_VALIDITY_MS: u64 = 90 * 24 * 60 * 60 * 1000;

/// 一台设备被主密钥授权使用的凭据。
#[derive(Clone, PartialEq, Eq)]
pub struct DeviceAuthorization {
    identity: IdentityId,
    device: DeviceDescriptor,
    label: String,
    issued_at_ms: u64,
    sequence: u64,
    nonce: [u8; NONCE_LEN],
    signature: [u8; 64],
}

impl DeviceAuthorization {
    /// 由主密钥签发一份设备授权。
    ///
    /// # Errors
    ///
    /// 标签超过 [`MAX_LABEL`] 字节时返回 [`CryptoError::TextTooLong`]；系统随机源不可用时
    /// 返回错误。
    #[cfg(feature = "std")]
    pub fn issue(
        identity: &Identity,
        device: &DeviceDescriptor,
        label: &str,
        sequence: u64,
        issued_at_ms: u64,
    ) -> Result<Self> {
        let nonce = random::<NONCE_LEN>()?;
        Self::issue_with_nonce(identity, device, label, sequence, issued_at_ms, nonce)
    }

    /// 用指定随机数签发，便于重现固定测试向量。
    ///
    /// # Errors
    ///
    /// 标签超过 [`MAX_LABEL`] 字节时返回 [`CryptoError::TextTooLong`]。
    pub fn issue_with_nonce(
        identity: &Identity,
        device: &DeviceDescriptor,
        label: &str,
        sequence: u64,
        issued_at_ms: u64,
        nonce: [u8; NONCE_LEN],
    ) -> Result<Self> {
        let mut record = Self {
            identity: identity.id(),
            device: *device,
            label: label.to_owned(),
            issued_at_ms,
            sequence,
            nonce,
            signature: [0u8; 64],
        };
        let payload = record.payload()?;
        record.signature = identity.sign(&payload);
        Ok(record)
    }

    fn payload(&self) -> Result<Vec<u8>> {
        let mut writer = Writer::new();
        writer.u8(RECORD_VERSION);
        writer.raw(self.identity.as_bytes());
        writer.raw(self.device.signing_bytes());
        writer.raw(self.device.agreement_bytes());
        writer.raw(self.device.kem_digest_bytes());
        writer.text(&self.label, MAX_LABEL, "device label")?;
        writer.u64(self.issued_at_ms);
        writer.u64(self.sequence);
        writer.raw(&self.nonce);
        Ok(writer.finish())
    }

    /// 签名字节覆盖的规范编码（不含签名本身）。
    ///
    /// # Errors
    ///
    /// 标签超长时返回错误。
    pub fn signing_payload(&self) -> Result<Vec<u8>> {
        self.payload()
    }

    /// 完整线格式：规范编码后接签名。
    ///
    /// # Errors
    ///
    /// 标签超长时返回错误。
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut bytes = self.payload()?;
        bytes.extend_from_slice(&self.signature);
        Ok(bytes)
    }

    /// 解析线格式。
    ///
    /// # Errors
    ///
    /// 版本未知、长度不足、字段超限或尾部多余字节时返回错误。
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let mut reader = Reader::new(bytes);
        let version = reader.u8("authorization version")?;
        if version != RECORD_VERSION {
            return Err(CryptoError::UnknownVersion { version });
        }
        let identity = IdentityId::from_bytes(reader.array("identity")?);
        let signing = reader.array("device signing key")?;
        let agreement = reader.array("device agreement key")?;
        let kem = reader.array("device kem digest")?;
        let label = reader.text(MAX_LABEL, "device label")?.to_owned();
        let issued_at_ms = reader.u64("issued at")?;
        let sequence = reader.u64("sequence")?;
        let nonce = reader.array("nonce")?;
        let signature = reader.array("authorization signature")?;
        reader.finish()?;
        Ok(Self {
            identity,
            device: DeviceDescriptor::from_bytes(signing, agreement, kem),
            label,
            issued_at_ms,
            sequence,
            nonce,
            signature,
        })
    }

    /// 校验签名与内部绑定：身份标识必须与签名公钥一致。
    ///
    /// 这里不检查有效期；同时需要判断时间的调用方用 [`Self::verify_at`]。
    ///
    /// # Errors
    ///
    /// 身份不符返回 [`CryptoError::WrongIdentity`]，签名不符返回
    /// [`CryptoError::InvalidSignature`]。
    pub fn verify(&self, identity: &IdentityPublic) -> Result<()> {
        if self.identity != identity.id() {
            return Err(CryptoError::WrongIdentity);
        }
        identity.verify(&self.payload()?, &self.signature)
    }

    /// 校验签名与有效期。
    ///
    /// # Errors
    ///
    /// 除 [`Self::verify`] 的错误外，`now_ms` 超过有效期时返回
    /// [`CryptoError::AuthorizationExpired`]。
    pub fn verify_at(&self, identity: &IdentityPublic, now_ms: u64) -> Result<()> {
        self.verify(identity)?;
        if now_ms > self.valid_until_ms() {
            return Err(CryptoError::AuthorizationExpired {
                valid_until_ms: self.valid_until_ms(),
            });
        }
        Ok(())
    }

    /// 记录仍然有效的截止时刻，Unix 毫秒。
    #[must_use]
    pub const fn valid_until_ms(&self) -> u64 {
        self.issued_at_ms.saturating_add(AUTHORIZATION_VALIDITY_MS)
    }

    /// 在给定时刻是否仍在有效期内。
    #[must_use]
    pub const fn is_valid_at(&self, now_ms: u64) -> bool {
        now_ms <= self.valid_until_ms()
    }

    /// 被授权设备的标识。
    #[must_use]
    pub fn device(&self) -> DeviceId {
        self.device.id()
    }

    /// 被授权设备的描述。
    #[must_use]
    pub const fn device_descriptor(&self) -> &DeviceDescriptor {
        &self.device
    }

    /// 记录归属的身份。
    #[must_use]
    pub const fn identity(&self) -> IdentityId {
        self.identity
    }

    /// 人类可读的设备标签。
    #[must_use]
    pub fn label(&self) -> &str {
        &self.label
    }

    /// 签发时间，Unix 毫秒。
    #[must_use]
    pub const fn issued_at_ms(&self) -> u64 {
        self.issued_at_ms
    }

    /// 单调序号，同一身份下严格递增。
    #[must_use]
    pub const fn sequence(&self) -> u64 {
        self.sequence
    }

    /// 随机数，用于识别重复提交。
    #[must_use]
    pub const fn nonce(&self) -> &[u8; NONCE_LEN] {
        &self.nonce
    }

    /// 主密钥签名。
    #[must_use]
    pub const fn signature(&self) -> &[u8; 64] {
        &self.signature
    }

    /// 记录内容的摘要，用于去重与日志定位。
    #[must_use]
    pub fn digest(&self) -> hash::Hash {
        hash::digest(
            "meshline.device.authorization.v1",
            &[self.identity.as_bytes(), self.device.id().as_bytes()],
        )
    }
}

impl core::fmt::Debug for DeviceAuthorization {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("DeviceAuthorization")
            .field("identity", &self.identity)
            .field("device", &self.device.id())
            .field("label", &self.label)
            .field("sequence", &self.sequence)
            .finish_non_exhaustive()
    }
}
