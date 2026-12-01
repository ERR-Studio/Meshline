// SPDX-License-Identifier: GPL-3.0-or-later
//! 完整设备公钥：固定描述 + 后量子封装公钥。

use alloc::vec::Vec;
use core::fmt;

use meshline_core::DeviceId;
use ml_kem::EncapsulationKey768;

use crate::{
    agreement::AgreementPublicKey,
    device::descriptor::{DeviceDescriptor, kem_digest},
    device::keys::KEM_PUBLIC_LEN,
    error::{CryptoError, Result},
};

/// 一台设备的完整公开材料：描述 + 后量子封装公钥。
#[derive(Clone, PartialEq, Eq)]
pub struct DevicePublicKeys {
    descriptor: DeviceDescriptor,
    kem: Vec<u8>,
}

impl DevicePublicKeys {
    /// 由描述与封装公钥构造，并校验摘要与描述一致。
    ///
    /// # Errors
    ///
    /// 封装公钥长度不符或摘要与描述不符时返回 [`CryptoError::IdentityMismatch`]。
    pub fn new(descriptor: DeviceDescriptor, kem_public: Vec<u8>) -> Result<Self> {
        if kem_public.len() != KEM_PUBLIC_LEN {
            return Err(CryptoError::malformed("kem public key has the wrong width"));
        }
        if !crate::hash::ct_eq(&kem_digest(&kem_public), descriptor.kem_digest_bytes()) {
            return Err(CryptoError::IdentityMismatch {
                what: "kem public key does not match its descriptor digest",
            });
        }
        Ok(Self::from_verified(descriptor, kem_public))
    }

    /// 由「摘要已经核对过」的材料直接构造；只有 [`DeviceKeys`] 与 [`Self::new`] 调用。
    pub(crate) fn from_verified(descriptor: DeviceDescriptor, kem: Vec<u8>) -> Self {
        Self { descriptor, kem }
    }

    /// 固定宽度描述。
    #[must_use]
    pub const fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    /// 后量子封装公钥字节。
    #[must_use]
    pub fn kem_bytes(&self) -> &[u8] {
        &self.kem
    }

    /// 解析封装公钥。
    ///
    /// # Errors
    ///
    /// 公钥不合法时返回 [`CryptoError::AgreementFailed`]。
    pub fn encapsulation_key(&self) -> Result<EncapsulationKey768> {
        let key = ml_kem::Key::<EncapsulationKey768>::try_from(self.kem.as_slice())
            .map_err(|_| CryptoError::AgreementFailed)?;
        EncapsulationKey768::new(&key).map_err(|_| CryptoError::AgreementFailed)
    }

    /// 协商公钥（X25519 + ML-KEM-768），供会话建立使用。
    ///
    /// 长度在构造 [`Self`] 时已经校验过，因此这里不会失败。
    #[must_use]
    pub fn agreement_public(&self) -> AgreementPublicKey {
        AgreementPublicKey::from_parts(*self.descriptor.agreement_bytes(), self.kem.clone())
    }

    /// 设备标识。
    #[must_use]
    pub fn id(&self) -> DeviceId {
        self.descriptor.id()
    }
}

impl fmt::Debug for DevicePublicKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DevicePublicKeys({})", self.id())
    }
}
