// SPDX-License-Identifier: GPL-3.0-or-later
//! BLAKE3 哈希：本 crate 唯一的摘要算法（ADR-0006）。
//!
//! 本模块只用 `core` + `alloc`，Substrate runtime 可以把同一套类型与域分隔约定直接编进去。
//! 所有摘要都走 BLAKE3 的 derive-key 模式，并把上下文串作为派生标签：不同用途的哈希
//! （身份标识、设备标识、指纹校验、Merkle 节点）不共享同一套域，也不会互相替代。
//!
//! 拼接歧义由长度前缀消除：`H("ab" ‖ "c")` 与 `H("a" ‖ "bc")` 的输入不同。

use alloc::string::String;
use alloc::vec::Vec;

use blake3::Hasher;
use subtle::ConstantTimeEq;

use crate::error::{CryptoError, Result};

pub mod merkle;

/// 摘要宽度，单位为字节。
pub const HASH_LEN: usize = 32;

/// 一段 32 字节摘要。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Hash([u8; HASH_LEN]);

impl Hash {
    /// 摘要宽度，单位为字节。
    pub const LEN: usize = HASH_LEN;

    /// 由原始字节构造。
    #[must_use]
    pub const fn from_bytes(bytes: [u8; HASH_LEN]) -> Self {
        Self(bytes)
    }

    /// 借出原始字节。
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; HASH_LEN] {
        &self.0
    }

    /// 渲染成小写十六进制，便于日志与调试。
    #[must_use]
    pub fn to_hex(&self) -> String {
        let mut out = String::with_capacity(HASH_LEN * 2);
        for byte in self.0 {
            out.push(char::from(HEX[(byte >> 4) as usize]));
            out.push(char::from(HEX[(byte & 0x0f) as usize]));
        }
        out
    }

    /// 解析小写十六进制摘要。
    ///
    /// # Errors
    ///
    /// 长度不等于 64、或含非十六进制字符时返回 [`CryptoError::Malformed`]。
    pub fn from_hex(text: &str) -> Result<Self> {
        let bytes = text.as_bytes();
        if bytes.len() != HASH_LEN * 2 {
            return Err(CryptoError::malformed("hash hex length is not 64"));
        }
        let mut out = [0u8; HASH_LEN];
        for (index, pair) in bytes.chunks_exact(2).enumerate() {
            let hi =
                hex_nibble(pair[0]).ok_or_else(|| CryptoError::malformed("non-hex hash digit"))?;
            let lo =
                hex_nibble(pair[1]).ok_or_else(|| CryptoError::malformed("non-hex hash digit"))?;
            out[index] = hi << 4 | lo;
        }
        Ok(Self(out))
    }

    /// 常数时间比较。
    #[must_use]
    pub fn ct_eq(&self, other: &Self) -> bool {
        bool::from(self.0.ct_eq(&other.0))
    }
}

const HEX: &[u8; 16] = b"0123456789abcdef";

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

impl core::fmt::Debug for Hash {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Hash({})", self.to_hex())
    }
}

impl core::fmt::Display for Hash {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.to_hex())
    }
}

/// 计算带域分隔标签的 BLAKE3 摘要。
///
/// `context` 是用途标签，必须短于 255 字节（BLAKE3 的 derive-key 模式限制）；本 crate 内
/// 的标签都是编译期常量，长度由类型系统之外的人工约定保证。
#[must_use]
pub fn digest(context: &str, parts: &[&[u8]]) -> Hash {
    let mut hasher = Hasher::new_derive_key(context);
    for part in parts {
        // 长度前缀消除拼接歧义；u64 足够覆盖任何线格式字段。
        let len = part.len() as u64;
        hasher.update(&len.to_be_bytes());
        hasher.update(part);
    }
    Hash(*hasher.finalize().as_bytes())
}

/// 计算摘要并取前 8 字节，用于标签和检查值。
pub(crate) fn digest8(context: &str, parts: &[&[u8]]) -> [u8; 8] {
    let mut out = [0u8; 8];
    out.copy_from_slice(&digest(context, parts).as_bytes()[..8]);
    out
}

/// 常数时间比较两段字节。
pub(crate) fn ct_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    bool::from(left.ct_eq(right))
}

/// 把若干段字节按长度前缀拼进一个缓冲区，供签名与摘要复用。
pub(crate) fn joined(parts: &[&[u8]]) -> Vec<u8> {
    let total: usize = parts.iter().map(|part| part.len() + 4).sum();
    let mut out = Vec::with_capacity(total);
    for part in parts {
        let len = part.len() as u64;
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(part);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contexts_separate_domains() {
        assert_ne!(digest("a.v1", &[b"x"]), digest("b.v1", &[b"x"]));
    }

    #[test]
    fn length_prefixes_disambiguate_concatenation() {
        assert_ne!(
            digest("t.v1", &[b"ab", b"c"]),
            digest("t.v1", &[b"a", b"bc"])
        );
    }

    #[test]
    fn hex_roundtrip() {
        let hash = digest("hex.v1", &[b"payload"]);
        assert_eq!(Hash::from_hex(&hash.to_hex()).expect("roundtrip"), hash);
    }

    #[test]
    fn hex_parsing_rejects_bad_text() {
        assert!(Hash::from_hex("00").is_err());
        assert!(Hash::from_hex(&"z".repeat(64)).is_err());
        assert!(Hash::from_hex(&"AB".repeat(32)).is_err());
    }

    #[test]
    fn constant_time_compare_matches_equality() {
        assert!(ct_eq(b"abcd", b"abcd"));
        assert!(!ct_eq(b"abcd", b"abce"));
        assert!(!ct_eq(b"abcd", b"abc"));
    }
}
