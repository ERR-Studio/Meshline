//! 远端分片仓库：一片一片地经 [`meshline_transport::Channel`] 搬到别的节点。
//!
//! 这一层把「分片在别人那里」做成一件可验证的事，而不是一句配置声明：
//!
//! - [`frame`]：定界帧。长度有上界，正文长度必须与字节数相符，用途未知就拒绝。
//! - [`PeerAuth`]：对端认证。每一帧都带设备签名，签名覆盖用途、键、随机数与摘要；没有匿名入口。
//! - [`RemoteShardStore`]：请求端。超时与链路故障按不可达重试（有界），摘要不符一次都不重试。
//! - [`ShardService`]：收件端。先验身份再碰字节；删除请求明确拒绝；每个对端有自己的配额。
//! - [`QuotaConfig`]：单个对端能往本端推多少分片。
//!
//! 两边都只认 `Channel` trait，不知道链路是互联网、蓝牙还是 LoRa（`C-LINK-2`）。

mod auth;
mod client;
mod dispatch;
pub mod frame;
mod health;
mod pending;
mod policy;
mod quota;
mod reply;
mod server;

pub use auth::{PeerAuth, PeerStanding};
pub use client::RemoteShardStore;
pub use frame::{MAX_FRAME, Refusal, ShardFrame, ShardProof, max_body};
pub use policy::{ASSUMED_MIN_BYTES_PER_SEC, Counts, RequestPolicy, object_budget};
pub use quota::QuotaConfig;
pub use server::ShardService;
