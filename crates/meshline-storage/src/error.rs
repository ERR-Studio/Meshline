//! `meshline-storage` 的失败原因。

/// 存储层的失败原因。
#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    /// 冗余参数不可用。
    #[error("invalid erasure policy: {reason}")]
    InvalidPolicy {
        /// 具体的非法之处。
        reason: &'static str,
    },
    /// 本地加密失败。
    #[error("local encryption failed: {reason}")]
    Encrypt {
        /// 失败原因，不得包含明文或密钥材料。
        reason: &'static str,
    },
    /// 分片或纠删编码失败。
    #[error("sharding failed: {reason}")]
    Encode {
        /// 失败原因。
        reason: &'static str,
    },
}
