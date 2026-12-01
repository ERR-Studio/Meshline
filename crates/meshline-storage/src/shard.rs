//! 分片与其完整性摘要。

use twox_hash::xxhash64::Hasher;

/// 摘要的种子。固定常量，保证同一段字节在任何节点算出的摘要一致。
const DIGEST_SEED: u64 = 0x6d65_7368_6c69_6e65;

/// 分片完整性摘要。
///
/// 非密码学摘要（xxh3-64）：它只负责发现传输、落盘或核对过程中的损坏，不承担认证责任——
/// 密文的真实性由端侧 AEAD 在解封时判定。
///
/// TODO(§9#5 / ADR-0006)：分片摘要的最终算法跟着密码算法 ADR 走，该 ADR 仍在审（当前提案
/// 0006，尚未合入 `docs/decisions/`），因此这里保持 xxh3-64，不提前断言结论。换的时候只需改
/// [`ShardDigest::of`] 与 `ShardDigest` 的内部表示，清单格式与调用方不动。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct ShardDigest(u64);

impl ShardDigest {
    /// 计算一段分片字节的摘要。
    #[must_use]
    pub fn of(bytes: &[u8]) -> Self {
        Self(Hasher::oneshot(DIGEST_SEED, bytes))
    }

    /// 原始值，用于清单存储与比较。
    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }

    /// 字节是否与摘要相符。
    #[must_use]
    pub fn matches(self, bytes: &[u8]) -> bool {
        Self::of(bytes) == self
    }
}

/// 一个编码后的分片。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Shard {
    /// 分片在编码集合中的序号：`[0, k)` 是数据分片，之后是校验分片。
    pub index: u16,
    /// 分片字节，属于密文。
    pub bytes: Vec<u8>,
    /// 编码时算出的摘要，取回时逐片核对。
    pub digest: ShardDigest,
}

impl Shard {
    /// 构造分片并同时算出摘要。
    #[must_use]
    pub fn new(index: u16, bytes: Vec<u8>) -> Self {
        let digest = ShardDigest::of(&bytes);
        Self {
            index,
            bytes,
            digest,
        }
    }

    /// 分片字节是否与自身摘要相符。
    #[must_use]
    pub fn verify(&self) -> bool {
        self.digest.matches(&self.bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digest_detects_every_single_bit_flip() {
        let mut bytes = vec![0x5a_u8; 64];
        let digest = ShardDigest::of(&bytes);
        assert!(digest.matches(&bytes));
        for offset in 0..bytes.len() {
            for bit in 0..8 {
                bytes[offset] ^= 1 << bit;
                assert!(!digest.matches(&bytes), "flip at {offset}/{bit} undetected");
                bytes[offset] ^= 1 << bit;
            }
        }
    }

    #[test]
    fn digest_distinguishes_length_and_content() {
        assert_ne!(ShardDigest::of(b"a"), ShardDigest::of(b"b"));
        assert_ne!(ShardDigest::of(b"ab"), ShardDigest::of(b"a"));
    }

    #[test]
    fn a_tampered_shard_fails_verification() {
        let shard = Shard::new(3, vec![1, 2, 3, 4]);
        assert!(shard.verify());
        let mut tampered = shard.clone();
        tampered.bytes[0] = 9;
        assert!(!tampered.verify());
    }
}
