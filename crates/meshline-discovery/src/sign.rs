// SPDX-License-Identifier: GPL-3.0-or-later
//! Ed25519 签名（ADR-0006：本工作区唯一的签名算法）。
//!
//! 记录与 bootstrap 版本的签发者不是身份主密钥：身份主密钥只用于设备授权、吊销与 Channel
//! 发布（`C-DEV-2`、`C-SEC-4`）。DHT 记录用的是**节点自己的**签名钥匙，因此这里直接给出一个
//! 薄的 Ed25519 封装，而不是借用 `meshline_crypto::Identity` 的签名入口。
//!
//! 不引入新算法、不引入新密码库：`ed25519-dalek` 就是 ADR-0006 选定并已通过 cargo-deny 的实现。

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};

/// 一把签名钥匙（私钥）。
pub struct Key {
    signing: SigningKey,
}

impl Key {
    /// 由 32 字节种子构造。
    #[must_use]
    pub fn from_seed(seed: &[u8; 32]) -> Self {
        Self {
            signing: SigningKey::from_bytes(seed),
        }
    }

    /// 生成一把新钥匙。
    ///
    /// # Errors
    ///
    /// 操作系统随机源不可用时返回错误。
    pub fn generate() -> Result<Self, crate::DiscoveryError> {
        let mut seed = [0u8; 32];
        getrandom::fill(&mut seed).map_err(|_| {
            crate::DiscoveryError::Randomness("operating system randomness unavailable")
        })?;
        Ok(Self::from_seed(&seed))
    }

    /// 对应的公钥字节。
    #[must_use]
    pub fn public(&self) -> [u8; 32] {
        self.signing.verifying_key().to_bytes()
    }

    /// 签一段字节。
    #[must_use]
    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.signing.sign(message).to_bytes()
    }
}

impl core::fmt::Debug for Key {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        // 私钥永远不进日志；打印公钥足够定位。
        f.debug_struct("Key")
            .field("public", &hex(&self.public()))
            .finish_non_exhaustive()
    }
}

/// 校验一段签名。
///
/// 公钥或签名不是合法曲线点时返回假，而不是 panic：这两段字节都可能来自网络。
#[must_use]
pub fn verify(public: &[u8; 32], message: &[u8], signature: &[u8; 64]) -> bool {
    let Ok(key) = VerifyingKey::from_bytes(public) else {
        return false;
    };
    key.verify_strict(message, &Signature::from_bytes(signature))
        .is_ok()
}

/// 小写十六进制，仅供日志与调试。
#[must_use]
pub fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(char::from(HEX[(byte >> 4) as usize]));
        out.push(char::from(HEX[(byte & 0x0f) as usize]));
    }
    out
}

const HEX: &[u8; 16] = b"0123456789abcdef";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_signature_verifies_only_against_its_own_message_and_key() {
        let key = Key::generate().expect("randomness");
        let other = Key::generate().expect("randomness");
        let signature = key.sign(b"meshline");
        assert!(verify(&key.public(), b"meshline", &signature));
        assert!(!verify(&key.public(), b"meshline!", &signature));
        assert!(!verify(&other.public(), b"meshline", &signature));
    }

    #[test]
    fn garbage_public_keys_and_signatures_are_rejected_without_panicking() {
        assert!(!verify(&[0xff; 32], b"x", &[0xff; 64]));
    }
}
