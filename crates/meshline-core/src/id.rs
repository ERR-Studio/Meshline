// SPDX-License-Identifier: GPL-3.0-or-later
//! 定长标识（规格 §8「组件关系」：客户端、传输层、存储层与激励链共同引用的句柄）。
//!
//! 标识只是 32 字节的封装，本身不含任何密码学运算。字节如何产生由 `meshline-crypto`
//! 决定，对应规格 §9 第 5 项（密码算法与吊销传播）；本类型只负责持有、比较与文本化。

use core::fmt;
use core::str::FromStr;

use crate::{Error, error::decode_hex};

const ID_LEN: usize = 32;

macro_rules! identifier {
    ($name:ident, $doc:expr) => {
        #[doc = $doc]
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name([u8; ID_LEN]);

        impl $name {
            /// 标识的定长宽度，单位为字节。
            pub const LEN: usize = ID_LEN;

            /// 由原始字节构造。字节来源由上层决定，本类型不做校验。
            #[must_use]
            pub const fn from_bytes(bytes: [u8; ID_LEN]) -> Self {
                Self(bytes)
            }

            /// 借出原始字节，用于线上编码与哈希。
            #[must_use]
            pub const fn as_bytes(&self) -> &[u8; ID_LEN] {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                for byte in self.0 {
                    write!(f, "{byte:02x}")?;
                }
                Ok(())
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({self})", stringify!($name))
            }
        }

        impl FromStr for $name {
            type Err = Error;

            fn from_str(text: &str) -> Result<Self, Error> {
                let bytes = decode_hex(text, ID_LEN)?;
                let mut out = [0u8; ID_LEN];
                out.copy_from_slice(&bytes);
                Ok(Self(out))
            }
        }
    };
}

identifier!(
    IdentityId,
    "一个身份（规格「好友与身份确认」：身份由所持密钥自证，不对应中心账号）。"
);
identifier!(
    DeviceId,
    "一台设备的子密钥身份（规格「多设备」：子密钥负责实际通信，可单独吊销）。"
);
identifier!(
    NodeId,
    "网络上的一个可达端点。与身份无关：同一身份可经多个端点出现。"
);
identifier!(
    MessageId,
    "一条消息在本地账本中的编号（规格「消息状态机」）。"
);
identifier!(
    BlobId,
    "一块已加密内容在存储层的寻址标识（规格「4. 存储层」）。"
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_roundtrip() {
        let bytes = [0xab; ID_LEN];
        let id = NodeId::from_bytes(bytes);
        assert_eq!(id.to_string(), "ab".repeat(32));
        let parsed: NodeId = id.to_string().parse().expect("roundtrip");
        assert_eq!(parsed, id);
        assert_eq!(id.as_bytes(), &bytes);
    }

    #[test]
    fn distinct_types_do_not_mix() {
        let raw = [1u8; ID_LEN];
        let identity = IdentityId::from_bytes(raw);
        let device = DeviceId::from_bytes(raw);
        assert_eq!(identity.as_bytes(), device.as_bytes());
        assert_ne!(format!("{identity:?}"), format!("{device:?}"));
    }

    #[test]
    fn rejects_malformed_text() {
        assert!("".parse::<BlobId>().is_err());
        assert!("zz".repeat(32).as_str().parse::<BlobId>().is_err());
    }
}
