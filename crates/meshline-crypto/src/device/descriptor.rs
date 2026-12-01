// SPDX-License-Identifier: GPL-3.0-or-later
//! 设备描述：固定宽度的设备公开标识。
//!
//! 描述由三把公钥的材料组成——Ed25519 签名公钥、X25519 协商公钥、ML-KEM-768 封装公钥的
//! 摘要（32 字节）。总量固定 96 字节，可以直接写进联系人邀请的二维码；1184 字节的封装公钥
//! 本身只在会话预共享包里出现，靠这里的摘要钉住。

use core::fmt;

use ed25519_dalek::{Signature, VerifyingKey};
use meshline_core::DeviceId;
use x25519_dalek::PublicKey;

use crate::{
    error::{CryptoError, Result},
    hash,
};

/// 设备标识的域分隔标签：`H(标签, 签名公钥 ‖ 协商公钥 ‖ 封装公钥摘要)`。
const ID_LABEL: &str = "meshline.device.v1";

/// 封装公钥摘要的域分隔标签。
const KEM_LABEL: &str = "meshline.device.kem.v1";

/// 描述中封装公钥摘要的宽度。
pub const KEM_DIGEST_LEN: usize = hash::HASH_LEN;

/// 计算封装公钥的摘要。
#[must_use]
pub fn kem_digest(kem_public: &[u8]) -> [u8; hash::HASH_LEN] {
    *hash::digest(KEM_LABEL, &[kem_public]).as_bytes()
}

/// 设备描述：固定宽度，可安全放进联系人邀请与授权记录。
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct DeviceDescriptor {
    signing: [u8; 32],
    agreement: [u8; 32],
    kem: [u8; hash::HASH_LEN],
}

impl DeviceDescriptor {
    /// 由三段字节构造（封装公钥只取摘要）。
    #[must_use]
    pub const fn from_bytes(
        signing: [u8; 32],
        agreement: [u8; 32],
        kem_digest: [u8; hash::HASH_LEN],
    ) -> Self {
        Self {
            signing,
            agreement,
            kem: kem_digest,
        }
    }

    /// 签名公钥字节。
    #[must_use]
    pub const fn signing_bytes(&self) -> &[u8; 32] {
        &self.signing
    }

    /// 协商公钥字节。
    #[must_use]
    pub const fn agreement_bytes(&self) -> &[u8; 32] {
        &self.agreement
    }

    /// 封装公钥摘要。
    #[must_use]
    pub const fn kem_digest_bytes(&self) -> &[u8; hash::HASH_LEN] {
        &self.kem
    }

    /// 设备标识；由三段材料共同决定。
    #[must_use]
    pub fn id(&self) -> DeviceId {
        DeviceId::from_bytes(
            *hash::digest(ID_LABEL, &[&self.signing, &self.agreement, &self.kem]).as_bytes(),
        )
    }

    /// 解析签名公钥。
    ///
    /// # Errors
    ///
    /// 字节不是合法的 Ed25519 压缩点时返回 [`CryptoError::Malformed`]。
    pub fn verifying_key(&self) -> Result<VerifyingKey> {
        VerifyingKey::from_bytes(&self.signing)
            .map_err(|_| CryptoError::malformed("device signing key is not a curve point"))
    }

    /// 协商公钥。
    #[must_use]
    pub fn agreement_key(&self) -> PublicKey {
        PublicKey::from(self.agreement)
    }

    /// 校验一段由本设备签名钥匙签出的签名。
    ///
    /// # Errors
    ///
    /// 公钥非法或签名不符时返回错误。
    pub fn verify(&self, message: &[u8], signature: &[u8; 64]) -> Result<()> {
        self.verifying_key()?
            .verify_strict(message, &Signature::from_bytes(signature))
            .map_err(|_| CryptoError::InvalidSignature)
    }
}

impl fmt::Debug for DeviceDescriptor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DeviceDescriptor({})", self.id())
    }
}
