// SPDX-License-Identifier: GPL-3.0-or-later
//! 元数据封装：sealed sender、每条消息一把内容钥匙、ADR-0009 的定长分桶与小时级时间。
//!
//! 设计要点：**外层不放封装**。一次混合封装（1.2 KB 量级）会把最小档位 1 KiB 撑爆，所以每个
//! 对端对先建立一次共享密钥（[`crate::session::SessionHello`]），信封本身只带收件人标签、
//! 包裹后的内容钥匙与密文。
//!
//! 转发节点（中继、存储、旁观者）能看到的只有：版本、长度档位、8 字节收件人标签、包裹好的
//! 内容钥匙与 1 小时粒度的时间桶（ADR-0009 §2、§3）。发送方身份、收件人身份、精确时间与正文
//! 都在内层，用一次性内容钥匙加密，填充区由 CSPRNG 填充而非零（C-SEC-2、C-SEC-7）。
//!
//! 发送方认证在内层完成：[`SealedEnvelope::authenticate`] 用联系人里保存的设备公钥校验内层
//! 签名。sealed sender 的代价是收件人不能靠外层确认「谁发的」。

pub mod bucket;
pub mod envelope;
pub mod header;
pub mod helpers;
pub mod opener;
pub mod sealer;

pub use envelope::{EnvelopeFields, SealedEnvelope, payload_capacity};
pub use opener::Opener;
pub use sealer::Sealer;

/// 外层格式版本。
pub const SEAL_VERSION: u8 = 1;

/// 包裹内容钥匙所用随机数的长度。
pub const WRAP_NONCE_LEN: usize = 24;

/// 包裹后的内容钥匙长度（32 字节钥匙 + 16 字节 AEAD 标签）。
pub const WRAPPED_KEY_LEN: usize = 32 + 16;

use alloc::vec::Vec;

use crate::error::Result;

/// 封装侧：把信封字段与正文封成一段定长密文。
pub trait MetadataSealer: Send + Sync {
    /// 封装一条信封。
    ///
    /// # Errors
    ///
    /// 内容超过最大档位（第 8 档要改走文件存储）、或随机源不可用时返回错误；不得返回部分
    /// 明文作为回退。
    fn seal(&self, fields: &EnvelopeFields, payload: &[u8]) -> Result<Vec<u8>>;
}

/// 解封侧：只有持有同一份共享密钥的收件设备能调用。
pub trait MetadataOpener: Send + Sync {
    /// 解开一段封好的信封。
    ///
    /// # Errors
    ///
    /// 不是发给本设备的、被截断或被改动的数据一律返回 [`crate::CryptoError::DecryptionFailed`]。
    fn open(&self, sealed: &[u8]) -> Result<SealedEnvelope>;
}
