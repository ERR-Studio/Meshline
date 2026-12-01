// SPDX-License-Identifier: GPL-3.0-or-later
//! 键派生用的 BLAKE3 摘要（ADR-0006、ADR-0012）。
//!
//! 构造与 `meshline_crypto::hash::digest` 完全一致：BLAKE3 的 derive-key 模式，上下文串作为域
//! 分隔标签，每段输入前置 8 字节大端长度，消除 `H("ab" ‖ "c")` 与 `H("a" ‖ "bc")` 的歧义。
//!
//! 为什么这个 crate 不直接依赖 `meshline-crypto`：架构图把发现放在 `core` 之上、`crypto` 之外
//! （`docs/ARCHITECTURE.md` 依赖方向），而摘要构造是 ADR 写死的六行。这里复制的是**构造**，不是
//! 算法实现——算法仍由工作区唯一的 BLAKE3 依赖提供。

use blake3::Hasher;

/// 一段 32 字节摘要。
pub type Digest = [u8; 32];

/// 按域分隔计算摘要。
#[must_use]
pub fn digest(context: &str, parts: &[&[u8]]) -> Digest {
    let mut hasher = Hasher::new_derive_key(context);
    for part in parts {
        let len = part.len() as u64;
        hasher.update(&len.to_be_bytes());
        hasher.update(part);
    }
    *hasher.finalize().as_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domain_separation_actually_separates() {
        let a = digest("meshline/peer", &[b"subject"]);
        let b = digest("meshline/relay", &[b"subject"]);
        assert_ne!(a, b, "the same subject under two types is two keys");
    }

    #[test]
    fn length_prefixing_removes_concatenation_ambiguity() {
        assert_ne!(
            digest("meshline/test", &[b"ab", b"c"]),
            digest("meshline/test", &[b"a", b"bc"])
        );
    }
}
