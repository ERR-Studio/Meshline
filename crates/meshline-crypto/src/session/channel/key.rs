//! 频道密钥：只有所有者持有，经所有者签名的信封分发。

use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::{error::Result, seed::random};

/// 频道密钥，drop 时清零。
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct ChannelKey(pub(crate) [u8; 32]);

impl ChannelKey {
    /// 生成一把新密钥。
    ///
    /// # Errors
    ///
    /// 随机源不可用时返回错误。
    pub fn generate() -> Result<Self> {
        Ok(Self(random::<32>()?))
    }

    /// 由备份字节恢复。
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// 导出字节，只用于端侧备份。
    #[must_use]
    pub const fn to_bytes(&self) -> [u8; 32] {
        self.0
    }
}

impl core::fmt::Debug for ChannelKey {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("ChannelKey(<redacted>)")
    }
}
