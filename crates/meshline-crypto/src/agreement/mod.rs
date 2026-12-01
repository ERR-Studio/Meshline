// SPDX-License-Identifier: GPL-3.0-or-later
//! 混合密钥协商：X25519 + ML-KEM-768（ADR-0006）。
//!
//! 两段共享秘密一起进 BLAKE3，任一段被攻破都不足以得到会话密钥：后量子那一半对付「先存
//! 后解」的量子攻击；X25519 那一半保证即使对方的 ML-KEM 封装公钥被攻击者替换（它在联系人
//! 邀请里只以摘要出现），攻击者仍然拿不到 X25519 静态私钥，因而拿不到会话密钥。
//!
//! 协商放在 [`KeyAgreement`] trait 后面，唯一的生产实现是设备的密钥对
//! （[`crate::device::DeviceKeys`]）：一台设备用同一对静态钥匙对外提供身份与协商能力，
//! 不再另造一份「会话专用」钥匙。将来换算法只换实现。

use alloc::vec::Vec;

use ml_kem::EncapsulationKey768;
use x25519_dalek::PublicKey;
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::{
    device::keys::KEM_PUBLIC_LEN,
    error::{CryptoError, Result},
    hash,
};

#[cfg(feature = "std")]
pub mod hybrid;

/// ML-KEM-768 封装密文的字节宽度。
pub const KEM_CIPHERTEXT_LEN: usize = 1088;

/// X25519 公钥的字节宽度。
pub const X25519_LEN: usize = 32;

/// 协商公钥的线格式宽度。
pub const AGREEMENT_PUBLIC_LEN: usize = X25519_LEN + KEM_PUBLIC_LEN;

/// 混合协商得到的共享密钥，drop 时清零。
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct SharedSecret([u8; 32]);

impl SharedSecret {
    /// 由派生的 32 字节构造（会话根密钥派生封装密钥时使用）。
    pub(crate) const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// 借出字节；只允许交给派生步骤。
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl core::fmt::Debug for SharedSecret {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("SharedSecret(<redacted>)")
    }
}

/// 一方的协商公钥：X25519 静态公钥 + ML-KEM-768 封装公钥。
#[derive(Clone, PartialEq, Eq)]
pub struct AgreementPublicKey {
    x25519: [u8; X25519_LEN],
    kem: Vec<u8>,
}

impl AgreementPublicKey {
    /// 由两段公钥字节构造。
    ///
    /// # Errors
    ///
    /// ML-KEM 公钥长度不符时返回 [`CryptoError::AgreementFailed`]。
    pub fn new(x25519: [u8; X25519_LEN], kem: Vec<u8>) -> Result<Self> {
        if kem.len() != KEM_PUBLIC_LEN {
            return Err(CryptoError::AgreementFailed);
        }
        Ok(Self { x25519, kem })
    }

    /// 由「宽度已经由类型保证」的两段码流直接构造。
    pub(crate) fn from_parts(x25519: [u8; X25519_LEN], kem: Vec<u8>) -> Self {
        Self { x25519, kem }
    }

    /// X25519 公钥字节。
    #[must_use]
    pub const fn x25519_bytes(&self) -> &[u8; X25519_LEN] {
        &self.x25519
    }

    /// ML-KEM 封装公钥字节。
    #[must_use]
    pub fn kem_bytes(&self) -> &[u8] {
        &self.kem
    }

    fn x25519_key(&self) -> PublicKey {
        PublicKey::from(self.x25519)
    }

    fn kem_key(&self) -> Result<EncapsulationKey768> {
        let key = ml_kem::Key::<EncapsulationKey768>::try_from(self.kem.as_slice())
            .map_err(|_| CryptoError::AgreementFailed)?;
        EncapsulationKey768::new(&key).map_err(|_| CryptoError::AgreementFailed)
    }

    /// 线格式：`x25519 ‖ ML-KEM 封装公钥`。
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(AGREEMENT_PUBLIC_LEN);
        out.extend_from_slice(&self.x25519);
        out.extend_from_slice(&self.kem);
        out
    }

    /// 解析线格式。
    ///
    /// # Errors
    ///
    /// 长度不符时返回 [`CryptoError::AgreementFailed`]。
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        if bytes.len() != AGREEMENT_PUBLIC_LEN {
            return Err(CryptoError::AgreementFailed);
        }
        let mut x25519 = [0u8; X25519_LEN];
        x25519.copy_from_slice(&bytes[..X25519_LEN]);
        Ok(Self {
            x25519,
            kem: bytes[X25519_LEN..].to_vec(),
        })
    }
}

impl core::fmt::Debug for AgreementPublicKey {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let digest = hash::digest("meshline.agreement.public.v1", &[&self.to_bytes()]);
        write!(f, "AgreementPublicKey({}…)", &digest.to_hex()[..16])
    }
}

/// 发起方带出去的封装：临时 X25519 公钥 + ML-KEM 封装密文。
#[derive(Clone, PartialEq, Eq)]
pub struct AgreementCiphertext {
    ephemeral: [u8; X25519_LEN],
    encapsulated: Vec<u8>,
}

impl AgreementCiphertext {
    /// 临时 X25519 公钥字节。
    #[must_use]
    pub const fn ephemeral_bytes(&self) -> &[u8; X25519_LEN] {
        &self.ephemeral
    }

    /// ML-KEM 封装密文字节。
    #[must_use]
    pub fn encapsulated_bytes(&self) -> &[u8] {
        &self.encapsulated
    }

    /// 线格式：`临时公钥 ‖ 封装密文`。
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(X25519_LEN + self.encapsulated.len());
        out.extend_from_slice(&self.ephemeral);
        out.extend_from_slice(&self.encapsulated);
        out
    }

    /// 解析线格式。
    ///
    /// # Errors
    ///
    /// 长度不符时返回 [`CryptoError::AgreementFailed`]。
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        if bytes.len() != X25519_LEN + KEM_CIPHERTEXT_LEN {
            return Err(CryptoError::AgreementFailed);
        }
        let mut ephemeral = [0u8; X25519_LEN];
        ephemeral.copy_from_slice(&bytes[..X25519_LEN]);
        Ok(Self {
            ephemeral,
            encapsulated: bytes[X25519_LEN..].to_vec(),
        })
    }
}

impl core::fmt::Debug for AgreementCiphertext {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("AgreementCiphertext")
            .field("encapsulated_len", &self.encapsulated.len())
            .finish_non_exhaustive()
    }
}

/// 密钥协商原语。
pub trait KeyAgreement: Send + Sync {
    /// 本方长期协商公钥。
    fn public(&self) -> &AgreementPublicKey;

    /// 作为发起方，对 `peer` 的长期公钥封装一次共享密钥。
    ///
    /// # Errors
    ///
    /// 对方公钥无效、DH 退化或随机源不可用时返回 [`CryptoError::AgreementFailed`]。
    fn encapsulate(
        &self,
        peer: &AgreementPublicKey,
        transcript: &[u8],
    ) -> Result<(AgreementCiphertext, SharedSecret)>;

    /// 作为接收方，解开对方带过来的封装。
    ///
    /// # Errors
    ///
    /// 封装格式不合法或 DH 退化时返回 [`CryptoError::AgreementFailed`]。
    fn decapsulate(&self, sent: &AgreementCiphertext, transcript: &[u8]) -> Result<SharedSecret>;
}
