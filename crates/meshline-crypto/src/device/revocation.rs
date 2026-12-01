// SPDX-License-Identifier: GPL-3.0-or-later
//! 吊销记录：主密钥签名的「这一把设备子密钥作废」。
//!
//! 记录自带被吊销设备的描述（含签名公钥与封装公钥的摘要），因此只持有身份公钥的联系人
//! ——不需要那台设备的任何东西——就能独立校验它。吊销改变不了身份标识，也不影响同身份的
//! 其他设备（规格 C-DEV-3）。记录很小（约 200 字节），适合日后经 ADR 定案的吊销传播通道
//! 原样转发；本 crate 不实现那个通道。

use alloc::vec::Vec;

#[cfg(feature = "std")]
use crate::seed::random;
use meshline_core::{DeviceId, IdentityId};

use crate::{
    device::{authorization::RECORD_VERSION, descriptor::DeviceDescriptor},
    error::{CryptoError, Result},
    hash,
    identity::{Identity, IdentityPublic},
    wire::{Reader, Writer},
};

/// 吊销记录携带的随机数宽度。
pub const NONCE_LEN: usize = 16;

/// 一份设备吊销声明。
#[derive(Clone, PartialEq, Eq)]
pub struct Revocation {
    identity: IdentityId,
    device: DeviceDescriptor,
    revoked_at_ms: u64,
    sequence: u64,
    nonce: [u8; NONCE_LEN],
    signature: [u8; 64],
}

impl Revocation {
    /// 由主密钥签发。
    ///
    /// # Errors
    ///
    /// 系统随机源不可用时返回错误。
    #[cfg(feature = "std")]
    pub fn issue(
        identity: &Identity,
        device: &DeviceDescriptor,
        sequence: u64,
        revoked_at_ms: u64,
    ) -> Result<Self> {
        let nonce = random::<NONCE_LEN>()?;
        Ok(Self::issue_with_nonce(
            identity,
            device,
            sequence,
            revoked_at_ms,
            nonce,
        ))
    }

    /// 用指定随机数签发，便于重现固定测试向量。
    #[must_use]
    pub fn issue_with_nonce(
        identity: &Identity,
        device: &DeviceDescriptor,
        sequence: u64,
        revoked_at_ms: u64,
        nonce: [u8; NONCE_LEN],
    ) -> Self {
        let mut record = Self {
            identity: identity.id(),
            device: *device,
            revoked_at_ms,
            sequence,
            nonce,
            signature: [0u8; 64],
        };
        record.signature = identity.sign(&record.payload());
        record
    }

    fn payload(&self) -> Vec<u8> {
        let mut writer = Writer::new();
        writer.u8(RECORD_VERSION);
        writer.raw(self.identity.as_bytes());
        writer.raw(self.device.signing_bytes());
        writer.raw(self.device.agreement_bytes());
        writer.raw(self.device.kem_digest_bytes());
        writer.u64(self.revoked_at_ms);
        writer.u64(self.sequence);
        writer.raw(&self.nonce);
        writer.finish()
    }

    /// 签名字节覆盖的规范编码（不含签名本身）。
    #[must_use]
    pub fn signing_payload(&self) -> Vec<u8> {
        self.payload()
    }

    /// 完整线格式。
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = self.payload();
        bytes.extend_from_slice(&self.signature);
        bytes
    }

    /// 解析线格式。
    ///
    /// # Errors
    ///
    /// 版本未知、长度不足或尾部多余字节时返回错误。
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let mut reader = Reader::new(bytes);
        let version = reader.u8("revocation version")?;
        if version != RECORD_VERSION {
            return Err(CryptoError::UnknownVersion { version });
        }
        let identity = IdentityId::from_bytes(reader.array("identity")?);
        let signing = reader.array("device signing key")?;
        let agreement = reader.array("device agreement key")?;
        let kem = reader.array("device kem digest")?;
        let revoked_at_ms = reader.u64("revoked at")?;
        let sequence = reader.u64("sequence")?;
        let nonce = reader.array("nonce")?;
        let signature = reader.array("revocation signature")?;
        reader.finish()?;
        Ok(Self {
            identity,
            device: DeviceDescriptor::from_bytes(signing, agreement, kem),
            revoked_at_ms,
            sequence,
            nonce,
            signature,
        })
    }

    /// 校验签名与内部绑定。
    ///
    /// # Errors
    ///
    /// 身份不符返回 [`CryptoError::WrongIdentity`]，签名不符返回
    /// [`CryptoError::InvalidSignature`]。
    pub fn verify(&self, identity: &IdentityPublic) -> Result<()> {
        if self.identity != identity.id() {
            return Err(CryptoError::WrongIdentity);
        }
        identity.verify(&self.payload(), &self.signature)
    }

    /// 被吊销设备的标识。
    #[must_use]
    pub fn device(&self) -> DeviceId {
        self.device.id()
    }

    /// 被吊销设备的描述。
    #[must_use]
    pub const fn device_descriptor(&self) -> &DeviceDescriptor {
        &self.device
    }

    /// 记录归属的身份。
    #[must_use]
    pub const fn identity(&self) -> IdentityId {
        self.identity
    }

    /// 吊销时间，Unix 毫秒。
    #[must_use]
    pub const fn revoked_at_ms(&self) -> u64 {
        self.revoked_at_ms
    }

    /// 单调序号，与授权记录共用一个序列。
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

    /// 记录摘要。
    #[must_use]
    pub fn digest(&self) -> hash::Hash {
        hash::digest(
            "meshline.device.revocation.v1",
            &[self.identity.as_bytes(), self.device.id().as_bytes()],
        )
    }
}

impl core::fmt::Debug for Revocation {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Revocation")
            .field("identity", &self.identity)
            .field("device", &self.device.id())
            .field("sequence", &self.sequence)
            .finish_non_exhaustive()
    }
}
