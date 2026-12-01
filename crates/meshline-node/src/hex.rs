// SPDX-License-Identifier: GPL-3.0-or-later
//! 十六进制编解码。
//!
//! 只用于配置文件与联系人簿里的字节（种子、节点标识、设备授权记录）。选十六进制而不是
//! base32 是因为这些字符串只给人看与复制，不需要可手抄——可手抄的短码在 `meshline-crypto`
//! 里，那里才有防抄错的检查字符。

use crate::NodeError;

/// 编成小写十六进制。
#[must_use]
pub fn encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(char::from_digit(u32::from(byte >> 4), 16).unwrap_or('0'));
        out.push(char::from_digit(u32::from(byte & 0x0f), 16).unwrap_or('0'));
    }
    out
}

/// 解码；长度必须是偶数。
///
/// # Errors
///
/// 长度是奇数或含字母表外字符时返回 [`NodeError::Malformed`]。
pub fn decode(text: &str) -> Result<Vec<u8>, NodeError> {
    let text = text.trim();
    if text.len() % 2 != 0 {
        return Err(NodeError::Malformed {
            what: "hex text has an odd number of digits",
        });
    }
    let mut out = Vec::with_capacity(text.len() / 2);
    let bytes = text.as_bytes();
    for pair in bytes.chunks(2) {
        let high = digit(pair[0])?;
        let low = digit(pair[1])?;
        out.push((high << 4) | low);
    }
    Ok(out)
}

fn digit(byte: u8) -> Result<u8, NodeError> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err(NodeError::Malformed {
            what: "hex text contains a character outside 0-9a-f",
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_arbitrary_bytes() {
        for len in 0..64 {
            let bytes: Vec<u8> = (0..len).map(|index| (index * 37 % 251) as u8).collect();
            assert_eq!(decode(&encode(&bytes)).expect("valid hex"), bytes);
        }
    }

    #[test]
    fn malformed_text_is_refused() {
        assert!(decode("abc").is_err());
        assert!(decode("zz").is_err());
    }
}
