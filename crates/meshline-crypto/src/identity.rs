// SPDX-License-Identifier: GPL-3.0-or-later
//! 身份：主密钥（Ed25519）及其公钥形态。
//!
//! 主密钥只在两件事上签名：授权设备子密钥、吊销设备子密钥（[`crate::device`]）。
//! 日常收发一律走设备子密钥（规格「多设备」C-DEV-2），主密钥不出现在通信路径上。

use core::fmt;

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use meshline_core::IdentityId;

use crate::{
    error::{CryptoError, Result},
    fingerprint::Fingerprint,
    hash,
    seed::Seed,
};

/// 身份标识的域分隔标签：`IdentityId = H(标签, 身份公钥)`。
const ID_LABEL: &str = "meshline.identity.v1";

/// 一个身份的私钥形态。
pub struct Identity {
    signing: SigningKey,
    public: IdentityPublic,
}

impl Identity {
    /// 由种子构造。同一份种子总是得到同一个身份。
    #[must_use]
    pub fn from_seed(seed: &Seed) -> Self {
        let signing = SigningKey::from_bytes(seed.expose());
        let public = IdentityPublic::from_key(signing.verifying_key());
        Self { signing, public }
    }

    /// 生成一个全新身份。
    ///
    /// # Errors
    ///
    /// 系统随机源不可用时返回错误。
    #[cfg(feature = "std")]
    pub fn generate() -> Result<Self> {
        Ok(Self::from_seed(&Seed::generate()?))
    }

    /// 本身份的公钥形态。
    #[must_use]
    pub const fn public(&self) -> &IdentityPublic {
        &self.public
    }

    /// 身份标识。
    #[must_use]
    pub const fn id(&self) -> IdentityId {
        self.public.id
    }

    /// 指纹，供线下比对。
    #[must_use]
    pub fn fingerprint(&self) -> Fingerprint {
        self.public.fingerprint()
    }

    /// 用主密钥签名。
    ///
    /// 允许的用途只有三处：设备授权记录、设备吊销记录、Channel 的发布与分发信封（规格
    /// C-SEC-4：频道所有者密钥只用于发布与授权）。日常消息一律用设备子密钥签名
    /// （C-DEV-2），这条边界由调用方守，`DeviceRegistry` 只接受设备签名。
    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.signing.sign(message).to_bytes()
    }
}

impl fmt::Debug for Identity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Identity")
            .field("fingerprint", &self.public.fingerprint())
            .finish_non_exhaustive()
    }
}

/// 一个身份的公开形态：联系人簿里保存的就是它。
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct IdentityPublic {
    key: VerifyingKey,
    id: IdentityId,
}

impl IdentityPublic {
    fn from_key(key: VerifyingKey) -> Self {
        let id = IdentityId::from_bytes(*hash::digest(ID_LABEL, &[key.as_bytes()]).as_bytes());
        Self { key, id }
    }

    /// 由 32 字节公钥构造；字节不是合法曲线点时失败。
    ///
    /// # Errors
    ///
    /// 公钥字节不是合法的 Ed25519 压缩点时返回 [`CryptoError::Malformed`]。
    pub fn from_bytes(bytes: [u8; 32]) -> Result<Self> {
        let key = VerifyingKey::from_bytes(&bytes)
            .map_err(|_| CryptoError::malformed("identity key is not a curve point"))?;
        Ok(Self::from_key(key))
    }

    /// 公钥字节。
    #[must_use]
    pub fn to_bytes(&self) -> [u8; 32] {
        self.key.to_bytes()
    }

    /// 身份标识。
    #[must_use]
    pub const fn id(&self) -> IdentityId {
        self.id
    }

    /// 指纹，供线下比对。
    #[must_use]
    pub fn fingerprint(&self) -> Fingerprint {
        Fingerprint::of(&self.id)
    }

    /// 校验一段主密钥签名。拒绝非规范的签名编码。
    ///
    /// # Errors
    ///
    /// 签名与消息或公钥不符时返回 [`CryptoError::InvalidSignature`]。
    pub fn verify(&self, message: &[u8], signature: &[u8; 64]) -> Result<()> {
        let signature = Signature::from_bytes(signature);
        self.key
            .verify_strict(message, &signature)
            .map_err(|_| CryptoError::InvalidSignature)
    }
}

impl fmt::Debug for IdentityPublic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "IdentityPublic({})", self.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seed_is_deterministic() {
        let seed = Seed::from_bytes([9u8; Seed::LEN]);
        let a = Identity::from_seed(&seed);
        let b = Identity::from_seed(&seed);
        assert_eq!(a.id(), b.id());
        assert_eq!(a.public().to_bytes(), b.public().to_bytes());
    }

    #[test]
    fn id_is_the_digest_of_the_public_key() {
        let identity = Identity::generate().expect("rng");
        let expected = IdentityId::from_bytes(
            *hash::digest(ID_LABEL, &[&identity.public().to_bytes()]).as_bytes(),
        );
        assert_eq!(identity.id(), expected);
    }

    #[test]
    fn signatures_verify_and_tampering_fails() {
        let identity = Identity::generate().expect("rng");
        let signature = identity.sign(b"authorize");
        assert!(identity.public().verify(b"authorize", &signature).is_ok());
        assert!(matches!(
            identity.public().verify(b"authorise", &signature),
            Err(CryptoError::InvalidSignature)
        ));
    }

    #[test]
    fn debug_redacts_secret_material() {
        let identity = Identity::from_seed(&Seed::from_bytes([1u8; Seed::LEN]));
        let rendered = format!("{identity:?}");
        assert!(!rendered.contains(&format!("{:02x}", 1u8).repeat(8)));
        assert!(rendered.contains("MHL1-"));
    }
}
