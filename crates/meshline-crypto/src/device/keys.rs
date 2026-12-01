//! 设备子密钥：Ed25519 签名钥匙 + X25519 静态协商钥匙 + ML-KEM-768 封装钥匙。
//!
//! 三把钥匙一起构成设备标识：任何一把被替换，`DeviceId` 都会变，所以记录里带着描述时
//! 无法只改其中一把。完整描述是固定 96 字节（两把曲线公钥 + 后量子封装公钥的摘要），
//! 可以在联系人邀请里带出去；1184 字节的封装公钥本身只在会话预共享包中传输，并受摘要钉住
//! （ADR-0006：混合 X25519 + ML-KEM-768）。

use alloc::vec::Vec;
use core::fmt;

use ed25519_dalek::{Signer, SigningKey};
use meshline_core::DeviceId;
use ml_kem::{DecapsulationKey768, EncapsulationKey768, KeyExport};
use x25519_dalek::{PublicKey, StaticSecret};

use crate::{
    agreement::AgreementPublicKey,
    device::descriptor::{DeviceDescriptor, kem_digest},
    error::{CryptoError, Result},
    seed::Seed,
};

/// 从主种子派生协商私钥的标签。
const AGREEMENT_LABEL: &str = "meshline.device.agreement.v1";

/// 从主种子派生 ML-KEM 种子前、后两半的标签。
const KEM_SEED_A: &str = "meshline.device.kem.a.v1";
const KEM_SEED_B: &str = "meshline.device.kem.b.v1";

/// ML-KEM-768 封装公钥的字节宽度。
pub const KEM_PUBLIC_LEN: usize = 1184;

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
    fn from_verified(descriptor: DeviceDescriptor, kem: Vec<u8>) -> Self {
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

/// 一台设备的完整私钥材料，只存在于设备本身上。
pub struct DeviceKeys {
    signing: SigningKey,
    agreement: StaticSecret,
    kem: DecapsulationKey768,
    agreement_public: AgreementPublicKey,
    public: DevicePublicKeys,
}

impl DeviceKeys {
    /// 生成一套全新设备密钥。
    ///
    /// # Errors
    ///
    /// 系统随机源不可用时返回错误。
    #[cfg(feature = "std")]
    pub fn generate() -> Result<Self> {
        Ok(Self::from_seed(&Seed::generate()?))
    }

    /// 由种子确定性地派生三把钥匙，彼此不共享字节。
    #[must_use]
    pub fn from_seed(seed: &Seed) -> Self {
        let signing = SigningKey::from_bytes(seed.expose());
        let agreement = StaticSecret::from(seed.derive(AGREEMENT_LABEL));
        let mut kem_seed = [0u8; 64];
        kem_seed[..32].copy_from_slice(&seed.derive(KEM_SEED_A));
        kem_seed[32..].copy_from_slice(&seed.derive(KEM_SEED_B));
        let kem = DecapsulationKey768::from_seed(ml_kem::Seed::from(kem_seed));
        let kem_public = kem.encapsulation_key().to_bytes();
        let descriptor = DeviceDescriptor::from_bytes(
            signing.verifying_key().to_bytes(),
            PublicKey::from(&agreement).to_bytes(),
            kem_digest(kem_public.as_slice()),
        );
        // 摘要由同一个公钥算出，绑定的不变量在这里由构造过程本身保证。
        let public = DevicePublicKeys::from_verified(descriptor, kem_public.as_slice().to_vec());
        let agreement_public = public.agreement_public();
        Self {
            signing,
            agreement,
            kem,
            agreement_public,
            public,
        }
    }

    /// 公开形态。
    #[must_use]
    pub const fn public(&self) -> &DevicePublicKeys {
        &self.public
    }

    /// 设备标识。
    #[must_use]
    pub fn id(&self) -> DeviceId {
        self.public.id()
    }

    /// 本设备的协商公钥（X25519 + ML-KEM-768）。
    #[must_use]
    pub fn agreement_public(&self) -> &AgreementPublicKey {
        &self.agreement_public
    }

    /// 用设备签名钥匙为任意应用数据签名（日常流量、信封内层、分发记录都用它）。
    ///
    /// 对应的校验入口是 [`crate::device::DeviceRegistry::verify_device_signature`]：
    /// 只有登记在册且未过期、未吊销的设备签名才会被接受。
    #[must_use]
    pub fn sign_challenge(&self, message: &[u8]) -> [u8; 64] {
        self.signing.sign(message).to_bytes()
    }

    /// 借出协商私钥，供 X25519 使用。
    pub(crate) const fn agreement_secret(&self) -> &StaticSecret {
        &self.agreement
    }

    /// 借出后量子解密钥匙。
    pub(crate) const fn kem_key(&self) -> &DecapsulationKey768 {
        &self.kem
    }

    /// ML-KEM 参数集标识，供线格式标记使用。
    pub(crate) const fn kem_parameter_set() -> &'static str {
        "ml-kem-768"
    }
}

impl fmt::Debug for DeviceKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "DeviceKeys({}, {})",
            self.id(),
            Self::kem_parameter_set()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "std")]
    #[test]
    fn id_binds_every_public_key() {
        let public = DeviceKeys::generate()
            .expect("rng")
            .public()
            .descriptor()
            .to_owned();
        let mutated = DeviceDescriptor::from_bytes(
            [7u8; 32],
            *public.agreement_bytes(),
            *public.kem_digest_bytes(),
        );
        assert_ne!(mutated.id(), public.id());
        let mutated = DeviceDescriptor::from_bytes(
            *public.signing_bytes(),
            [7u8; 32],
            *public.kem_digest_bytes(),
        );
        assert_ne!(mutated.id(), public.id());
        let mutated = DeviceDescriptor::from_bytes(
            *public.signing_bytes(),
            *public.agreement_bytes(),
            [7u8; 32],
        );
        assert_ne!(mutated.id(), public.id());
    }

    #[test]
    fn seed_derivation_is_stable() {
        let seed = Seed::from_bytes([5u8; Seed::LEN]);
        let a = DeviceKeys::from_seed(&seed);
        let b = DeviceKeys::from_seed(&seed);
        assert_eq!(a.id(), b.id());
        assert_ne!(
            a.public().descriptor().signing_bytes(),
            a.public().descriptor().agreement_bytes()
        );
    }

    #[cfg(feature = "std")]
    #[test]
    fn device_signatures_verify() {
        let keys = DeviceKeys::generate().expect("rng");
        let signature = keys.sign_challenge(b"hello");
        assert!(
            keys.public()
                .descriptor()
                .verify(b"hello", &signature)
                .is_ok()
        );
        assert!(matches!(
            keys.public().descriptor().verify(b"hellp", &signature),
            Err(CryptoError::InvalidSignature)
        ));
    }

    #[cfg(feature = "std")]
    #[test]
    fn debug_redacts_secret_material() {
        let keys = DeviceKeys::generate().expect("rng");
        assert!(format!("{keys:?}").starts_with("DeviceKeys("));
        assert!(!format!("{keys:?}").contains("ml-kem-768("));
    }
}
