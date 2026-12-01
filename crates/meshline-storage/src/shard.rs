// SPDX-License-Identifier: GPL-3.0-or-later
//! 分片完整性摘要（ADR-0006：BLAKE3-256 截断到 128 位）。
//!
//! 摘要只防**损坏**，不承担**认证**：它让读取路径发现传输、落盘或核对过程中的字节变化，
//! 而内容与元数据是否被伪造，由端侧 AEAD 在解封时判定。详见 crate 的 README。

/// 摘要在清单与线上传输里的宽度。
///
/// BLAKE3 输出 256 位；存到 128 位足够发现任何实际发生的损坏（随机碰撞概率 2^-128），
/// 也让每片元数据保持廉价。
pub const DIGEST_LEN: usize = 16;

/// 分片完整性摘要。
///
/// 类型是不透明的：调用方只能拿字节、比较与校验，不能假设它内部是什么。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct ShardDigest([u8; DIGEST_LEN]);

impl ShardDigest {
    /// 计算一段分片字节的摘要。
    #[must_use]
    pub fn of(bytes: &[u8]) -> Self {
        let full = blake3::hash(bytes);
        let mut truncated = [0_u8; DIGEST_LEN];
        truncated.copy_from_slice(&full.as_bytes()[..DIGEST_LEN]);
        Self(truncated)
    }

    /// 由线上或清单里的定长字节还原。字节来源不受信，本类型只负责持有。
    #[must_use]
    pub const fn from_bytes(bytes: [u8; DIGEST_LEN]) -> Self {
        Self(bytes)
    }

    /// 摘要字节，用于清单存储与比较。
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; DIGEST_LEN] {
        &self.0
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

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    #[test]
    fn digest_is_the_truncated_blake3_of_the_bytes() {
        assert_eq!(
            hex(ShardDigest::of(b"").as_bytes()),
            "af1349b9f5f9a1a6a0404dea36dcc949"
        );
        assert_eq!(
            hex(ShardDigest::of(b"meshline shard").as_bytes()),
            "447a462150166b1b1ad6cc556710cd81"
        );
    }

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
