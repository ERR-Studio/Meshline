//! # meshline-storage
//!
//! 存储微服务：本地加密 → 分片 → 纠删编码 → 分布到多个节点。对应规格「4. 存储层」。
//!
//! 与消息服务是并行关系，二者之间没有编译期依赖（消息服务只通过
//! [`meshline_core::ContentStore`] 调用本层）。写入顺序是不可回退的约束：明文不离开发送端，
//! 纠删编码只作用于密文。
//!
//! 真实的加密原语与纠删编码算法都还没有实现——它们分别取决于规格 §9 第 5 项与第 4 项的 ADR。
//! 本 crate 提供这两个接缝，并把写入顺序写成可执行的编排。

pub mod error;
pub mod policy;
pub mod write_path;

pub use error::StorageError;
pub use policy::ErasurePolicy;
pub use write_path::{ContentSealer, Distribution, Sealed, Shard, ShardEncoder, write};
