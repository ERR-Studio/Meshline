// SPDX-License-Identifier: GPL-3.0-or-later
//! 确认摘要：两个人面对面比对的那 6 位数字（和三个词）。
//!
//! 它由**双方完整邀请**共同算出，顺序无关（先排序再哈希）。所以任何一方手上的邀请被替换，
//! 两侧算出的摘要都会不同——这正是短码做不到的那一步。比对方式有两种：6 位十进制数字适合
//! 打电话念，三个词适合当面读；两者来自同一份摘要，等价。

use alloc::string::String;
use alloc::string::ToString;

use crate::{
    contact::offer::ContactOffer,
    error::{CryptoError, Result},
    hash,
};

/// 双方比对用的确认摘要。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ConfirmationDigest {
    digits: u32,
    words: [u8; 3],
}

impl ConfirmationDigest {
    /// 由两条邀请算出；参数顺序不影响结果。
    #[must_use]
    pub fn between(left: &ContactOffer, right: &ContactOffer) -> Self {
        let (first, second) = ordered(left, right);
        let digest = hash::digest(
            "meshline.confirmation.v1",
            &[first.digest().as_bytes(), second.digest().as_bytes()],
        );
        let bytes = digest.as_bytes();
        let digits = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) % 1_000_000;
        let words = [
            bytes[4] & 0x3f,
            bytes[5] & 0x3f,
            ((bytes[6] as u16 >> 2) & 0x3f) as u8,
        ];
        Self { digits, words }
    }

    /// 6 位数字的值。
    #[must_use]
    pub const fn digits(&self) -> u32 {
        self.digits
    }

    /// 渲染成 6 位十进制，前导零保留。
    #[must_use]
    pub fn digits_text(&self) -> String {
        let mut out = String::with_capacity(6);
        let text = self.digits.to_string();
        for _ in 0..6usize.saturating_sub(text.len()) {
            out.push('0');
        }
        out.push_str(&text);
        out
    }

    /// 三个词，供当面比对。
    #[must_use]
    pub fn words(&self) -> [&'static str; 3] {
        [
            WORD_LIST[usize::from(self.words[0])],
            WORD_LIST[usize::from(self.words[1])],
            WORD_LIST[usize::from(self.words[2])],
        ]
    }
}

fn ordered<'a>(
    left: &'a ContactOffer,
    right: &'a ContactOffer,
) -> (&'a ContactOffer, &'a ContactOffer) {
    if left.digest().as_bytes() <= right.digest().as_bytes() {
        (left, right)
    } else {
        (right, left)
    }
}

/// 校验对方读出的摘要与本端一致。
///
/// # Errors
///
/// 不一致时返回 [`CryptoError::ConfirmationMismatch`]；调用方必须中止这次交换，不得「再试一次
/// 看看」。
pub fn verify(
    left: &ContactOffer,
    right: &ContactOffer,
    compared: &ConfirmationDigest,
) -> Result<()> {
    if ConfirmationDigest::between(left, right) == *compared {
        Ok(())
    } else {
        Err(CryptoError::ConfirmationMismatch)
    }
}

/// 64 个短词，全部可由中文使用者读出，且互不为前缀。
const WORD_LIST: [&str; 64] = [
    "amber", "anchor", "apple", "arrow", "aspen", "atlas", "bamboo", "beacon", "birch", "bishop",
    "blade", "bloom", "bolt", "brick", "bridge", "brook", "cabin", "cactus", "candle", "carbon",
    "cedar", "chalk", "cliff", "cloud", "cobalt", "comet", "copper", "coral", "cotton", "crane",
    "delta", "denim", "dipper", "dock", "drum", "dune", "ember", "falcon", "fern", "field",
    "flint", "flute", "forge", "fox", "gable", "glacier", "granite", "grape", "harbor", "hazel",
    "hollow", "indigo", "iris", "ivory", "jade", "juniper", "kettle", "lagoon", "lark", "lemon",
    "linen", "lumen", "maple", "marble",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_list_is_complete_and_free_of_duplicates() {
        assert_eq!(WORD_LIST.len(), 64);
        for (index, word) in WORD_LIST.iter().enumerate() {
            assert!(!word.is_empty());
            for other in &WORD_LIST[index + 1..] {
                assert_ne!(word, other);
            }
        }
    }

    #[test]
    fn digits_are_zero_padded() {
        let digest = ConfirmationDigest {
            digits: 42,
            words: [0, 1, 2],
        };
        assert_eq!(digest.digits_text(), "000042");
    }
}
