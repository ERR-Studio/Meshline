// SPDX-License-Identifier: GPL-3.0-or-later
//! 错误类型（规格 §7「可扩展性」：组件边界以稳定、窄的接口为准）。

use alloc::vec::Vec;

/// crate 内通行的结果别名。
pub type Result<T> = core::result::Result<T, Error>;

/// 核心层能够表达的全部失败原因。
///
/// 这里不细分具体子系统：子系统自有错误类型保留在各自 crate，跨界时收敛成这两种。
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// 定长标识的文本形式非法（长度、编码或字符集不符）。
    #[error("invalid identifier: {reason}")]
    InvalidIdentifier {
        /// 具体的非法之处，用于日志与测试断言。
        reason: &'static str,
    },
    /// 子系统尚未接线，附上欠账的规格条款或待决问题编号。
    ///
    /// 骨架阶段用它取代任何假的实现：调用方拿到的是一个明确的欠账指针，而不是伪造结果。
    #[error("{subsystem} is not implemented yet: pending {pending}")]
    NotImplemented {
        /// 子系统名，例如 `hole punching`。
        subsystem: &'static str,
        /// 欠账的决策来源，例如 `spec §9 item 3`。
        pending: &'static str,
    },
}

/// 把一小段文本解码成固定长度的标识字节。
///
/// # Errors
///
/// 文本长度不等于 `len * 2`、含非十六进制字符，或含大写十六进制字母时失败。
pub(crate) fn decode_hex(text: &str, len: usize) -> Result<Vec<u8>> {
    let expected = len * 2;
    if text.len() != expected {
        return Err(Error::InvalidIdentifier {
            reason: "hex length does not match identifier width",
        });
    }
    let mut bytes = Vec::with_capacity(len);
    let mut chunk = text.as_bytes().chunks_exact(2);
    for pair in &mut chunk {
        let hi = hex_value(pair[0]).ok_or(Error::InvalidIdentifier {
            reason: "non-hexadecimal character",
        })?;
        let lo = hex_value(pair[1]).ok_or(Error::InvalidIdentifier {
            reason: "non-hexadecimal character",
        })?;
        bytes.push(hi << 4 | lo);
    }
    Ok(bytes)
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_wrong_length() {
        assert!(matches!(
            decode_hex("00", 32),
            Err(Error::InvalidIdentifier { .. })
        ));
    }

    #[test]
    fn rejects_uppercase_and_non_hex() {
        let text = "A".repeat(64);
        assert!(decode_hex(&text, 32).is_err());
        let text = "z".repeat(64);
        assert!(decode_hex(&text, 32).is_err());
    }

    #[test]
    fn decodes_lowercase_hex() {
        let text = "0f".repeat(32);
        let bytes = decode_hex(&text, 32).expect("valid hex");
        assert_eq!(bytes.len(), 32);
        assert!(bytes.iter().all(|byte| *byte == 0x0f));
    }
}
