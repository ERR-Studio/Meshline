//! `meshline-storage` 的失败原因。
//!
//! 每个变体都代表一次「失败关闭」：读取路径要么拿回完整密文，要么给出具体原因，不存在返回部分
//! 数据、返回明文或用空内容顶替的分支。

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
    /// 端侧解密失败。
    #[error("local decryption failed: {reason}")]
    Decrypt {
        /// 失败原因，不得包含明文或密钥材料。
        reason: &'static str,
    },
    /// 分片或纠删编码失败。
    #[error("sharding failed: {reason}")]
    Encode {
        /// 失败原因。
        reason: &'static str,
    },
    /// 由分片重建密文失败。
    #[error("reconstruction failed: {reason}")]
    Decode {
        /// 失败原因。
        reason: &'static str,
    },
    /// 某个分片的字节与清单里的摘要不符。
    #[error("shard {index} does not match its digest")]
    DigestMismatch {
        /// 摘要不符的分片序号。
        index: u16,
    },
    /// 可用分片不足重建门槛。
    #[error("only {have} shards are available, {need} are required")]
    ThresholdNotMet {
        /// 实际可用分片数。
        have: u16,
        /// 重建所需的最少分片数。
        need: u16,
    },
    /// 无法给出满足约束的分片分布。
    #[error("shard placement is not possible: {reason}")]
    Placement {
        /// 失败原因。
        reason: &'static str,
    },
    /// 有地方放下这条条带的节点太少：一条条带的任何节点最多拿 `m` 片。
    #[error("only {available} nodes have room for this stripe, {required} are required")]
    NotEnoughNodes {
        /// 至少需要几个有地方的节点。
        required: u32,
        /// 现在有几个。
        available: u32,
    },
    /// 分片搬运失败。
    #[error("shard store failure: {reason}")]
    Store {
        /// 失败原因。
        reason: &'static str,
    },
    /// 改参计划或修复计划所依据的清单已经被取代。
    #[error("the plan is stale: the manifest it was built from has been superseded")]
    StalePlan,
    /// 软删除的链上留痕被拒绝。
    #[error("tombstone was rejected by the chain client")]
    Chain,
    /// 本 crate 自身的不变量被破坏。
    #[error("storage invariant broken: {reason}")]
    Internal {
        /// 被破坏的不变量。
        reason: &'static str,
    },
}
