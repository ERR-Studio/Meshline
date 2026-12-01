// SPDX-License-Identifier: GPL-3.0-or-later
//! 不透明密钥材料（规格「多设备」：主密钥授权、子密钥通信；「6. 安全与隐私」）。
//!
//! 这里只有一个容器，没有算法。主密钥、设备子密钥与会话密钥都用它承载，具体位宽与用途由
//! 规格 §9 第 5 项的 ADR 决定。容器故意不实现 [`std::fmt::Display`]，[`std::fmt::Debug`]
//! 也只输出占位符，避免密钥经日志泄漏。

use std::fmt;

/// 一段密钥字节。
///
/// 规格 §6 的约束是「明文只出现在通信端侧」，因此本类型没有 `Clone` 之外的便捷序列化，
/// 也不进入任何错误信息。
pub struct KeyMaterial([u8; Self::LEN]);

impl KeyMaterial {
    /// 密钥材料宽度，单位为字节。
    pub const LEN: usize = 32;

    /// 由原始字节构造，不做算法校验。
    #[must_use]
    pub const fn from_bytes(bytes: [u8; Self::LEN]) -> Self {
        Self(bytes)
    }

    /// 借出密钥字节。
    ///
    /// 只应交给加密原语实现；调用方不得把它写进日志、错误或线协议。
    #[must_use]
    pub const fn expose(&self) -> &[u8; Self::LEN] {
        &self.0
    }
}

impl Clone for KeyMaterial {
    fn clone(&self) -> Self {
        Self(self.0)
    }
}

impl fmt::Debug for KeyMaterial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("KeyMaterial(<redacted>)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_never_prints_bytes() {
        let key = KeyMaterial::from_bytes([0x5a; KeyMaterial::LEN]);
        let rendered = format!("{key:?}");
        assert_eq!(rendered, "KeyMaterial(<redacted>)");
        assert!(!rendered.contains("5a") && !rendered.contains("90"));
    }

    #[test]
    fn bytes_roundtrip() {
        let bytes = [7u8; KeyMaterial::LEN];
        let key = KeyMaterial::from_bytes(bytes);
        assert_eq!(key.expose(), &bytes);
        assert_eq!(key.clone().expose(), &bytes);
    }
}
