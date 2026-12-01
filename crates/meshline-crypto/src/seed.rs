// SPDX-License-Identifier: GPL-3.0-or-later
//! 密钥种子、随机源与派生。
//!
//! 种子只在构造身份或设备密钥的那一刻存在；离开作用域时由 [`zeroize`] 清零。
//! 子密钥派生一律走 BLAKE3 的 derive-key 模式，标签写死在调用点，互不复用（ADR-0006）。

use core::fmt;

use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::error::Result;

/// 32 字节密钥种子，drop 时清零。
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct Seed([u8; Self::LEN]);

impl Seed {
    /// 种子宽度，单位为字节。
    pub const LEN: usize = 32;

    /// 由操作系统随机源生成。
    ///
    /// # Errors
    ///
    /// 操作系统随机源不可用时返回错误；调用方不得用可预测的值兜底。
    #[cfg(feature = "std")]
    pub fn generate() -> Result<Self> {
        Ok(Self(random()?))
    }

    /// 由既有 32 字节构造，用于本地备份恢复。
    #[must_use]
    pub const fn from_bytes(bytes: [u8; Self::LEN]) -> Self {
        Self(bytes)
    }

    /// 借出原始字节，用于喂给签名原语。
    pub(crate) const fn expose(&self) -> &[u8; Self::LEN] {
        &self.0
    }

    /// 按标签派生 32 字节，用于从同一份种子得到互不相关的子密钥。
    pub(crate) fn derive(&self, label: &str) -> [u8; 32] {
        *crate::hash::digest(
            "meshline.seed.derive.v1",
            &[label.as_bytes(), self.0.as_slice()],
        )
        .as_bytes()
    }
}

impl fmt::Debug for Seed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Seed(<redacted>)")
    }
}

/// 从操作系统随机源取 `N` 字节。
///
/// # Errors
///
/// 系统随机源不可用时返回错误。
#[cfg(feature = "std")]
pub(crate) fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).map_err(|_| crate::error::CryptoError::Malformed {
        what: "operating system randomness unavailable",
    })?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_never_prints_seed_bytes() {
        let seed = Seed::from_bytes([0x7f; Seed::LEN]);
        assert_eq!(format!("{seed:?}"), "Seed(<redacted>)");
    }

    #[cfg(feature = "std")]
    #[test]
    fn derivation_is_label_separated_and_deterministic() {
        let seed = Seed::from_bytes([3u8; Seed::LEN]);
        assert_eq!(seed.derive("one"), seed.derive("one"));
        assert_ne!(seed.derive("one"), seed.derive("two"));
        assert_ne!(random::<32>().expect("rng"), random::<32>().expect("rng"));
    }
}
