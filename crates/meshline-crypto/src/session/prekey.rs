// SPDX-License-Identifier: GPL-3.0-or-later
//! 预共享包：一次会话发起前，对方需要知道的那一份公开材料。
//!
//! 里面是身份公钥、设备的三把公钥（含 1184 字节的 ML-KEM 封装公钥）、签发时间与随机数，
//! 由设备签名钥匙签出。联系人邀请里只带了封装公钥的摘要，所以收到包的人必须先核对摘要，
//! 再核对「这个设备确实属于我以为的那个身份」。

use alloc::vec::Vec;

use crate::{
    device::keys::DeviceKeys,
    device::public::DevicePublicKeys,
    error::{CryptoError, Result},
    hash,
    identity::IdentityPublic,
    seed::random,
    wire::{Reader, Writer},
};

/// 预共享包的线格式版本。
pub const PREKEY_VERSION: u8 = 1;

/// 随机数宽度。
pub const NONCE_LEN: usize = 16;

/// 一份由设备签名的公开预共享包。
#[derive(Clone, PartialEq, Eq)]
pub struct PrekeyBundle {
    identity: IdentityPublic,
    device: DevicePublicKeys,
    issued_at_ms: u64,
    nonce: [u8; NONCE_LEN],
    signature: [u8; 64],
}

impl PrekeyBundle {
    /// 由设备自己签发一份包。
    ///
    /// # Errors
    ///
    /// 系统随机源不可用时返回错误。
    #[cfg(feature = "std")]
    pub fn issue(
        identity: &IdentityPublic,
        device: &DeviceKeys,
        issued_at_ms: u64,
    ) -> Result<Self> {
        let nonce = random::<NONCE_LEN>()?;
        Ok(Self::issue_with_nonce(
            identity,
            device,
            issued_at_ms,
            nonce,
        ))
    }

    /// 用指定随机数签发，便于重现固定测试向量。
    #[must_use]
    pub fn issue_with_nonce(
        identity: &IdentityPublic,
        device: &DeviceKeys,
        issued_at_ms: u64,
        nonce: [u8; NONCE_LEN],
    ) -> Self {
        let mut bundle = Self {
            identity: *identity,
            device: device.public().clone(),
            issued_at_ms,
            nonce,
            signature: [0u8; 64],
        };
        let payload = bundle.payload();
        bundle.signature = device.sign_challenge(&payload);
        bundle
    }

    fn payload(&self) -> Vec<u8> {
        let mut writer = Writer::new();
        writer.u8(PREKEY_VERSION);
        writer.raw(&self.identity.to_bytes());
        writer.raw(self.device.descriptor().signing_bytes());
        writer.raw(self.device.descriptor().agreement_bytes());
        writer.raw(self.device.descriptor().kem_digest_bytes());
        // 封装公钥长度固定为 1184，未用 `field` 是因为这里不需要可变长度语义。
        writer.raw(self.device.kem_bytes());
        writer.u64(self.issued_at_ms);
        writer.raw(&self.nonce);
        writer.finish()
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
    /// 版本未知、长度不足、封装公钥摘要不符或尾部多余字节时返回错误。
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let mut reader = Reader::new(bytes);
        let version = reader.u8("prekey version")?;
        if version != PREKEY_VERSION {
            return Err(CryptoError::UnknownVersion { version });
        }
        let identity = IdentityPublic::from_bytes(reader.array("identity key")?)?;
        let signing = reader.array("device signing key")?;
        let agreement = reader.array("device agreement key")?;
        let kem_digest = reader.array("device kem digest")?;
        let kem = reader
            .bytes(crate::device::keys::KEM_PUBLIC_LEN, "kem encapsulation key")?
            .to_vec();
        let descriptor =
            crate::device::descriptor::DeviceDescriptor::from_bytes(signing, agreement, kem_digest);
        let device = DevicePublicKeys::new(descriptor, kem)?;
        let issued_at_ms = reader.u64("issued at")?;
        let nonce = reader.array("nonce")?;
        let signature = reader.array("bundle signature")?;
        reader.finish()?;
        Ok(Self {
            identity,
            device,
            issued_at_ms,
            nonce,
            signature,
        })
    }

    /// 校验签名与内部绑定：设备标识必须由包内三把公钥推出。
    ///
    /// # Errors
    ///
    /// 签名不符返回 [`CryptoError::InvalidSignature`]；封装公钥与描述摘要不符由
    /// [`DevicePublicKeys::new`] 在解析阶段挡下。
    pub fn verify(&self) -> Result<()> {
        self.device
            .descriptor()
            .verify(&self.payload(), &self.signature)
    }

    /// 核对这个包确实属于某条已交换的联系人邀请：身份一致，且设备在邀请的设备列表里。
    ///
    /// # Errors
    ///
    /// 身份不同或设备不在邀请里时返回 [`CryptoError::IdentityMismatch`]。
    pub fn verify_against(&self, contact: &crate::contact::ContactOffer) -> Result<()> {
        self.verify()?;
        if self.identity.id() != contact.identity().id() {
            return Err(CryptoError::IdentityMismatch {
                what: "bundle identity differs from the contact's identity",
            });
        }
        if !contact.devices().contains(self.device.descriptor()) {
            return Err(CryptoError::IdentityMismatch {
                what: "bundle device is not among the contact's devices",
            });
        }
        Ok(())
    }

    /// 包自带的身份公钥。
    #[must_use]
    pub const fn identity(&self) -> &IdentityPublic {
        &self.identity
    }

    /// 包自带的设备公钥。
    #[must_use]
    pub const fn device(&self) -> &DevicePublicKeys {
        &self.device
    }

    /// 签发时间，Unix 毫秒。
    #[must_use]
    pub const fn issued_at_ms(&self) -> u64 {
        self.issued_at_ms
    }

    /// 包的摘要，供会话转录绑定使用。
    #[must_use]
    pub fn digest(&self) -> hash::Hash {
        hash::digest("meshline.session.prekey.v1", &[&self.to_bytes()])
    }
}

impl core::fmt::Debug for PrekeyBundle {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("PrekeyBundle")
            .field("identity", &self.identity.id())
            .field("device", &self.device.id())
            .field("issued_at_ms", &self.issued_at_ms)
            .finish_non_exhaustive()
    }
}

/// 供调用方确认「这个身份就是我要找的人」的辅助：比较身份指纹。
///
/// # Errors
///
/// 指纹不同时返回 [`CryptoError::IdentityMismatch`]。
pub fn require_identity(bundle: &PrekeyBundle, expected: &IdentityPublic) -> Result<()> {
    if bundle.identity().id() == expected.id() {
        Ok(())
    } else {
        Err(CryptoError::IdentityMismatch {
            what: "prekey bundle identity does not match the expected identity",
        })
    }
}
