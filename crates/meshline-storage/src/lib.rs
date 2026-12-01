//! # meshline-storage
//!
//! 存储微服务：本地加密 → 密文分片 → 纠删编码 → 分布到多个节点 → 按门槛重建。对应规格
//! 「4. 存储层」与 `docs/PROJECT-CONSTRAINTS.md` 的 C-STO-1…C-STO-5。
//!
//! 与消息服务是并行关系，二者之间没有编译期依赖。写入顺序是不可回退的约束：明文不离开发送端，
//! 纠删编码只作用于密文——这一点由类型守住，[`ErasureCoder`] 的入参只能是 [`Ciphertext`]。
//!
//! ## 分工
//!
//! - [`write_path`]：明文 → 密文 → 分片，顺序的唯一入口；[`ContentSealer`] 是需要 `meshline-crypto`
//!   实现的接缝（规格 §9#5 的密码算法 ADR 落地后接入）。
//! - [`codec`] / [`reed_solomon`]：GF(2^16) Reed-Solomon 接缝与实现，用 `reed-solomon-simd`
//!   而不是手写场运算。
//! - [`placement`]：rendezvous hashing 的分片落点，只看节点集合、种子与分片序号。
//! - [`read_path`]：取片、核摘要、重建、解密；任何不足都失败关闭。
//! - [`repair`]：缺片时按门槛重建缺失分片；[`migration`]：改参时生成取代清单并保留旧集合 30 天。
//! - [`delete`]：软删除，本端隐藏并留链上痕迹，没有远程擦除入口。
//! - [`remote`]：跨节点搬运。定界帧 + 设备签名 + 有界重试 + 每对端配额，两端都只认 `Channel`。
//! - [`routed`]：按落点分流——自己的分片进本地仓库，别人的走通道搬过去。
//!
//! ## 还没有做的
//!
//! - 分片落盘：本端仓库目前是进程内表，重启即失（`meshline-node` 用的是
//!   [`InMemoryShardStore`]）。跨节点分布已经是真的，盘上持久化还不是。
//! - 一帧一片：一片超过通道单帧上限时本端直接拒绝，没有把一片切成多帧的流式搬运。
//! - `meshline_core::ContentStore` 的实现留在 `meshline-node` 的装配层：`meshline_core::Error`
//!   目前只有「非法标识」与「未接线」两个变体，装不下一次真实的分片搬运失败，硬映射会把失败
//!   说成别的原因。给 core 增加一个存储错误变体属于 core 的归属范围，不在本 crate 里。

pub mod ciphertext;
pub mod codec;
pub mod delete;
pub mod error;
pub mod ids;
pub mod ledger;
pub mod lifecycle;
pub mod manifest;
pub mod migration;
pub mod peers;
pub mod placement;
pub mod planner;
pub mod policy;
pub mod read_path;
pub mod reed_solomon;
pub mod remote;
pub mod rendezvous;
pub mod repair;
pub(crate) mod repair_targets;
pub mod routed;
pub mod rs_decode;
pub mod service;
pub mod shard;
pub mod store;
pub mod stripe;
pub mod supersede;
pub mod tuning;
pub mod write_path;

pub use ciphertext::{Ciphertext, Sealed};
pub use codec::{EncodedObject, ErasureCoder, Stripe, StripeShape};
pub use delete::{SoftDelete, Visibility};
pub use error::StorageError;
pub use ids::{BlobIdSource, ContentBlobIds, CountingBlobIds};
pub use ledger::ManagedObject;
pub use manifest::{FIRST_GENERATION, ObjectManifest, ShardSlot, StripeLayout};
pub use migration::{MigrationPlan, SUPERSEDE_GRACE_MS};
pub use peers::{FixedPeers, PeerSet};
pub use placement::{NodeCapacity, PlacementPlan, ShardPlacement};
pub use policy::{ErasurePolicy, MAX_TOTAL_SHARDS};
pub use reed_solomon::ReedSolomon;
pub use remote::{
    ASSUMED_MIN_BYTES_PER_SEC, Counts, MAX_FRAME, PeerAuth, PeerStanding, QuotaConfig, Refusal,
    RemoteShardStore, RequestPolicy, ShardFrame, ShardProof, ShardService, object_budget,
};
pub use repair::{RepairPlan, RepairTarget};
pub use routed::RoutedStore;
pub use service::StorageService;
pub use shard::{Shard, ShardDigest};
pub use store::{InMemoryShardStore, ShardKey, ShardStore};
pub use stripe::{MAX_SHARD_BYTES, MIN_SHARD_BYTES, StripePlan};
pub use supersede::SupersededManifest;
pub use tuning::{
    DEFAULT_POLICY, SIZE_TIERS, SizeTier, default_policy, policy_for_size, validate_tiers,
};
pub use write_path::{ContentSealer, report_local_shards, seal_and_encode};
