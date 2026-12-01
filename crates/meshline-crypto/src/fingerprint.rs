// SPDX-License-Identifier: GPL-3.0-or-later
//! 身份指纹：`IdentityId` 的可离线比对的文本形式。
//!
//! 二进制形式的 `IdentityId` 是公钥摘要（32 字节）；人眼比对用这里的指纹：同样是摘要，
//! 但换成带版本号与校验和的 base32 文本，抄写错误会被校验和挡下。

use alloc::string::String;
use alloc::vec::Vec;

use core::fmt;
use core::str::FromStr;

use meshline_core::IdentityId;

use crate::{b32, error::CryptoError, error::Result, hash};

/// 指纹承载的摘要前缀长度（字节）。136 位足以区分身份，又短到能在屏幕上读出来。
const PREFIX_LEN: usize = 17;

/// 指纹文本的版本号；同时写进编码字节，供将来的格式升级区分。
pub const FINGERPRINT_VERSION: u8 = 1;

/// `IdentityId` 的人类可读指纹。
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Fingerprint {
    prefix: [u8; PREFIX_LEN],
}

impl Fingerprint {
    /// 由一个身份标识导出指纹。
    #[must_use]
    pub fn of(id: &IdentityId) -> Self {
        let mut prefix = [0u8; PREFIX_LEN];
        prefix.copy_from_slice(&id.as_bytes()[..PREFIX_LEN]);
        Self { prefix }
    }

    /// 指纹覆盖的摘要前缀。
    #[must_use]
    pub const fn digest_prefix(&self) -> &[u8; PREFIX_LEN] {
        &self.prefix
    }

    fn checksum(&self) -> [u8; 2] {
        let tag = hash::digest8(
            "meshline.fingerprint.v1",
            &[&[FINGERPRINT_VERSION], &self.prefix],
        );
        [tag[0], tag[1]]
    }

    fn encode(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(PREFIX_LEN + 3);
        bytes.push(FINGERPRINT_VERSION);
        bytes.extend_from_slice(&self.prefix);
        bytes.extend_from_slice(&self.checksum());
        bytes
    }

    /// 按 `MHL1-XXXX-XXXX-…` 的形式渲染。
    #[must_use]
    pub fn to_text(&self) -> String {
        let encoded = b32::encode(&self.encode());
        let mut out = String::with_capacity(encoded.len() + 10);
        out.push_str("MHL1");
        for (index, ch) in encoded.chars().enumerate() {
            if index % 4 == 0 {
                out.push('-');
            }
            out.push(ch);
        }
        out
    }
}

impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_text())
    }
}

impl fmt::Debug for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Fingerprint({})", self.to_text())
    }
}

impl FromStr for Fingerprint {
    type Err = CryptoError;

    /// 解析指纹文本。
    ///
    /// # Errors
    ///
    /// 前缀不是 `MHL1`、长度不符、含字母表外字符、版本号未知或校验和不符时失败。
    fn from_str(text: &str) -> Result<Self> {
        let stripped: String = text
            .chars()
            .filter(|ch| *ch != '-' && *ch != ' ')
            .collect::<String>()
            .to_ascii_uppercase();
        let body = stripped
            .strip_prefix("MHL1")
            .ok_or(CryptoError::InvalidIdentityText)?;
        let bytes = b32::decode(body, PREFIX_LEN + 3)?;
        if bytes[0] != FINGERPRINT_VERSION {
            return Err(CryptoError::UnknownVersion { version: bytes[0] });
        }
        let mut prefix = [0u8; PREFIX_LEN];
        prefix.copy_from_slice(&bytes[1..=PREFIX_LEN]);
        let parsed = Self { prefix };
        let expected = parsed.checksum();
        if !hash::ct_eq(&expected, &bytes[PREFIX_LEN + 1..]) {
            return Err(CryptoError::BadChecksum);
        }
        Ok(parsed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Fingerprint {
        Fingerprint::of(&IdentityId::from_bytes([0x42; 32]))
    }

    #[test]
    fn text_roundtrip() {
        let fingerprint = sample();
        let text = fingerprint.to_text();
        assert!(text.starts_with("MHL1-"));
        let parsed: Fingerprint = text.parse().expect("roundtrip");
        assert_eq!(parsed, fingerprint);
    }

    #[test]
    fn parsing_tolerates_case_and_separators() {
        let fingerprint = sample();
        let messy = fingerprint.to_text().to_lowercase().replace('-', " ");
        assert_eq!(messy.parse::<Fingerprint>().expect("lenient"), fingerprint);
    }

    #[test]
    fn single_character_change_breaks_the_checksum() {
        let text = sample().to_text();
        let mut chars: Vec<char> = text.chars().collect();
        let last = chars.len() - 1;
        chars[last] = if chars[last] == 'A' { 'B' } else { 'A' };
        let tampered: String = chars.into_iter().collect();
        assert!(matches!(
            tampered.parse::<Fingerprint>(),
            Err(CryptoError::BadChecksum) | Err(CryptoError::Malformed { .. })
        ));
    }

    #[test]
    fn rejects_foreign_prefix_and_versions() {
        assert!(matches!(
            "MHL2-0000".parse::<Fingerprint>(),
            Err(CryptoError::InvalidIdentityText)
        ));
        let mut bytes = sample().encode();
        bytes[0] = 9;
        let text = format!("MHL1-{}", b32::encode(&bytes));
        assert!(matches!(
            text.parse::<Fingerprint>(),
            Err(CryptoError::UnknownVersion { version: 9 })
        ));
    }
}
