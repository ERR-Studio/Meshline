// SPDX-License-Identifier: GPL-3.0-or-later
//! Crockford base32 编解码，以及 Crockford 的 mod-37 检查字符。
//!
//! 选它是因为字母表排除了 `U`、解码时把 `O` 视作 `0`、把 `I`/`L` 视作 `1`，
//! 让人工抄写格式（指纹、短码）的错误更容易被发现而不是被静默接受。

use alloc::string::String;
use alloc::vec::Vec;

use crate::{error::CryptoError, error::Result};

const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Crockford 的检查字符表，最后五位保留给 mod-37 的余数。
const CHECK: &[u8; 37] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ*~$=U";

/// 编成大写 base32，不带填充。
pub(crate) fn encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity((bytes.len() * 8).div_ceil(5));
    let mut acc: u32 = 0;
    let mut bits: u32 = 0;
    for &byte in bytes {
        acc = (acc << 8) | u32::from(byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(char::from(ALPHABET[((acc >> bits) & 0x1f) as usize]));
        }
    }
    if bits > 0 {
        out.push(char::from(ALPHABET[((acc << (5 - bits)) & 0x1f) as usize]));
    }
    out
}

/// 解码成恰好 `expected_len` 字节。
///
/// # Errors
///
/// 字符数与该字节数不匹配、字符不在字母表内，或末尾填充位不为零时返回
/// [`CryptoError::Malformed`]。
pub(crate) fn decode(text: &str, expected_len: usize) -> Result<Vec<u8>> {
    let expected_chars = (expected_len * 8).div_ceil(5);
    let mut values = Vec::with_capacity(text.len());
    for ch in text.chars() {
        values.push(
            value_of(ch)
                .ok_or_else(|| CryptoError::malformed("character outside base32 alphabet"))?,
        );
    }
    if values.len() != expected_chars {
        return Err(CryptoError::malformed(
            "base32 length does not match structure width",
        ));
    }
    let mut out = Vec::with_capacity(expected_len);
    let mut acc: u32 = 0;
    let mut bits: u32 = 0;
    for value in values {
        acc = (acc << 5) | u32::from(value);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push(((acc >> bits) & 0xff) as u8);
        }
    }
    if bits > 0 && acc & ((1 << bits) - 1) != 0 {
        return Err(CryptoError::malformed("nonzero trailing bits in base32"));
    }
    Ok(out)
}

/// 解码任意长度的 base32：字符数决定字节数（向下取整），末尾填充位必须为零。
///
/// # Errors
///
/// 字符不在字母表内，或末尾填充位非零时返回 [`CryptoError::Malformed`]。
pub(crate) fn decode_variable(text: &str) -> Result<Vec<u8>> {
    let mut values = Vec::with_capacity(text.len());
    for ch in text.chars() {
        values.push(
            value_of(ch)
                .ok_or_else(|| CryptoError::malformed("character outside base32 alphabet"))?,
        );
    }
    let mut out = Vec::with_capacity(values.len() * 5 / 8);
    let mut acc: u32 = 0;
    let mut bits: u32 = 0;
    for value in values {
        acc = (acc << 5) | u32::from(value);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push(((acc >> bits) & 0xff) as u8);
        }
    }
    if bits > 0 && acc & ((1 << bits) - 1) != 0 {
        return Err(CryptoError::malformed("nonzero trailing bits in base32"));
    }
    Ok(out)
}

/// 计算一段字符值的 Crockford 检查字符。
pub(crate) fn check_char(values: &[u8]) -> char {
    let mut acc: u64 = 0;
    for &value in values {
        acc = (acc * 32 + u64::from(value)) % 37;
    }
    char::from(CHECK[acc as usize])
}

/// 归一化一个检查字符：大小写不敏感，且必须是 37 符号表里的字符。
pub(crate) fn normalize_check_char(ch: char) -> Option<char> {
    // 先卡 ASCII：`ch as u8` 会把 `U+0135` 之类的字符截成 `'5'`，从而冒充检查字符。
    if !ch.is_ascii() {
        return None;
    }
    let upper = ch.to_ascii_uppercase();
    if CHECK.contains(&(upper as u8)) {
        Some(upper)
    } else {
        None
    }
}

/// 判断检查字符是否与给定字符值序列相符。
pub(crate) fn check_char_matches(values: &[u8], candidate: char) -> bool {
    check_char(values) == candidate
}

/// 把单个字符映射成 5 位值，`None` 表示不在字母表内。
pub(crate) fn value_of(ch: char) -> Option<u8> {
    let upper = ch.to_ascii_uppercase();
    match upper {
        '0' | 'O' => Some(0),
        '1' | 'I' | 'L' => Some(1),
        '2'..='9' => Some(upper as u8 - b'0'),
        'A'..='H' => Some(upper as u8 - b'A' + 10),
        'J' | 'K' => Some(upper as u8 - b'A' + 9),
        'M' | 'N' => Some(upper as u8 - b'A' + 8),
        'P'..='T' => Some(upper as u8 - b'A' + 7),
        'V'..='Z' => Some(upper as u8 - b'A' + 6),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alphabet_layout_is_the_crockford_one() {
        for (index, byte) in ALPHABET.iter().enumerate() {
            assert_eq!(value_of(char::from(*byte)), Some(index as u8));
        }
        assert_eq!(value_of('U'), None);
        assert_eq!(value_of('u'), None);
    }

    #[test]
    fn ambiguous_characters_are_merged() {
        assert_eq!(value_of('o'), value_of('0'));
        assert_eq!(value_of('i'), value_of('1'));
        assert_eq!(value_of('L'), value_of('l'));
    }

    #[test]
    fn decode_rejects_wrong_width_and_charset() {
        assert!(decode("00", 5).is_err());
        assert!(decode("UUUU", 2).is_err());
    }
}
