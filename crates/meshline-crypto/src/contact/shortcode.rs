// SPDX-License-Identifier: GPL-3.0-or-later
//! 短码：8 个字符，7 个由邀请摘要截断而来，1 个是 Crockford 校验符。
//!
//! 短码本身只有 35 位，**不足以单独防替换**：攻击者可以离线造出另一个邀请，撞上同一个
//! 短码（约 2^35 次哈希）。所以短码只用来「从一堆联系人里指认一个」，真正的把关是双方各自
//! 从完整邀请算出的确认摘要（[`crate::contact::ConfirmationDigest`]）。[`ShortCodeBook`]
//! 负责在本地识别「同一个短码对应了两个不同邀请」这种情况，并把它当成冲突而不是静默覆盖。

use alloc::collections::BTreeMap;
use alloc::string::String;

use crate::{
    b32,
    contact::offer::ContactOffer,
    error::{CryptoError, Result},
    hash::{self, Hash},
};

/// 数据字符数。
const DATA_CHARS: usize = 7;

/// 短码总长度（含校验符）。
pub const SHORT_CODE_LEN: usize = DATA_CHARS + 1;

/// 一段 8 字符短码。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ShortCode {
    bytes: [u8; SHORT_CODE_LEN],
}

impl ShortCode {
    /// 由一条邀请算出短码。
    #[must_use]
    pub fn of(offer: &ContactOffer) -> Self {
        let digest = offer.digest();
        let mut window = [0u8; 8];
        window[3..].copy_from_slice(&digest.as_bytes()[..5]);
        let truncated = u64::from_be_bytes(window) >> 5;
        let mut values = [0u8; DATA_CHARS];
        for (index, value) in values.iter_mut().enumerate() {
            let shift = 5 * (DATA_CHARS - 1 - index) as u32;
            *value = ((truncated >> shift) & 0x1f) as u8;
        }
        let mut bytes = [0u8; SHORT_CODE_LEN];
        for (index, value) in values.iter().enumerate() {
            bytes[index] = b32_char(*value);
        }
        bytes[DATA_CHARS] = b32::check_char(&values) as u8;
        Self { bytes }
    }

    /// 文本形式。
    #[must_use]
    pub fn as_str(&self) -> &str {
        // 不变量：bytes 只由本模块写入的 Crockford ASCII 字符构成（见 `of` 与 `parse`）。
        core::str::from_utf8(&self.bytes).expect("short code bytes are always ASCII")
    }

    /// 解析用户抄下来的短码；`O`/`I`/`L` 按 Crockford 规则归一。
    ///
    /// # Errors
    ///
    /// 长度不是 8、含字母表外字符或校验符不符时返回错误。
    pub fn parse(text: &str) -> Result<Self> {
        let normalized: String = text
            .chars()
            .filter(|ch| *ch != '-' && !ch.is_whitespace())
            .collect::<String>()
            .to_ascii_uppercase();
        if normalized.chars().count() != SHORT_CODE_LEN {
            return Err(CryptoError::malformed("short code is not 8 characters"));
        }
        let mut bytes = [0u8; SHORT_CODE_LEN];
        let mut values = [0u8; DATA_CHARS];
        for (index, ch) in normalized.chars().enumerate() {
            if index < DATA_CHARS {
                let value = b32::value_of(ch)
                    .ok_or_else(|| CryptoError::malformed("character outside base32 alphabet"))?;
                values[index] = value;
                bytes[index] = b32_char(value);
            } else {
                // 第 8 个字符来自 37 符号的检查表，可能不在数据字母表里（`*~$=U`）。
                bytes[DATA_CHARS] = b32::normalize_check_char(ch).ok_or_else(|| {
                    CryptoError::malformed("check symbol outside the crockford check table")
                })? as u8;
            }
        }
        if !b32::check_char_matches(&values, char::from(bytes[DATA_CHARS])) {
            return Err(CryptoError::BadChecksum);
        }
        Ok(Self { bytes })
    }

    /// 这条短码是否属于给定邀请。
    #[must_use]
    pub fn matches(&self, offer: &ContactOffer) -> bool {
        hash::ct_eq(&self.bytes, &Self::of(offer).bytes)
    }
}

fn b32_char(value: u8) -> u8 {
    const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    ALPHABET[usize::from(value & 0x1f)]
}

impl core::fmt::Display for ShortCode {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl core::fmt::Debug for ShortCode {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "ShortCode({})", self.as_str())
    }
}

/// 本端见过短码的索引：识别「一个短码对应两个不同邀请」。
#[derive(Default, Clone, Debug)]
pub struct ShortCodeBook {
    entries: BTreeMap<[u8; SHORT_CODE_LEN], Hash>,
}

impl ShortCodeBook {
    /// 建立空索引。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 记录一条邀请的短码。
    ///
    /// # Errors
    ///
    /// 同一个短码已经属于另一条邀请时返回 [`CryptoError::ShortCodeCollision`]；
    /// 重复登记同一条邀请是幂等的。
    pub fn insert(&mut self, offer: &ContactOffer) -> Result<()> {
        let code = ShortCode::of(offer).bytes;
        let digest = offer.digest();
        match self.entries.get(&code) {
            Some(existing) if existing.ct_eq(&digest) => Ok(()),
            Some(_) => Err(CryptoError::ShortCodeCollision),
            None => {
                self.entries.insert(code, digest);
                Ok(())
            }
        }
    }

    /// 用短码查证一条邀请：短码对不上或与已登记的另一条邀请冲突时都拒绝。
    ///
    /// # Errors
    ///
    /// 短码不属于该邀请、该短码未登记，或登记的是另一条邀请时返回
    /// [`CryptoError::ShortCodeCollision`]。
    pub fn resolve(&self, code: &ShortCode, offer: &ContactOffer) -> Result<()> {
        if !code.matches(offer) {
            return Err(CryptoError::ShortCodeCollision);
        }
        match self.entries.get(&code.bytes) {
            Some(known) if known.ct_eq(&offer.digest()) => Ok(()),
            _ => Err(CryptoError::ShortCodeCollision),
        }
    }

    /// 索引里登记了多少条短码。
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// 索引是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}
