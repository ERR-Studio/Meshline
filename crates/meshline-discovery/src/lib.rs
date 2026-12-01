// SPDX-License-Identifier: GPL-3.0-or-later
//! # meshline-discovery
//!
//! 节点发现：签名 bootstrap 版本链 + Kademlia DHT，两条路径互为备份（规格「节点发现」、
//! `C-DISC-1`/`C-DISC-2`、ADR-0012）。
//!
//! ## 两条路径都在
//!
//! - [`bootstrap`]：一份自签名、版本单调、可被任何人转发的列表。每次接受新版本都要过版本链、
//!   对称差预算与签名门槛（`4-of-7` 创世密钥，或 `≥3` 个运营者；升级门槛 `6-of-7` + 3 个运营者）。
//! - [`node::Discovery`]：启动时先把列表里的地址交给路由表并打一次 Kademlia bootstrap，之后发现
//!   与路由表维护全交给 DHT。列表整个不可达时，本机记住的对端（[`routing::SeedRoster`]）顶上；
//!   连它也没有时节点照样启动，只是暂时没有对端。
//!
//! 没有任何一段代码把「列表可达」写成入网前提（`C-DISC-3`），也没有任何一条发现路径能拿到消息
//! 明文或通信关系（`C-DISC-4`、`C-SEC-8`）：记录类型是九种可达性/容量/描述符记录，字段里没有
//! 好友、成员或订阅者。
//!
//! ## 记录
//!
//! [`record::Record`] 是自签名、自校验的：签名覆盖类型、键、时间与负载，键由负载与签发者算出来。
//! 把一条记录搬到别的键下、改一个字段、或者让签发者与主题对不上，都会在读取侧直接失效。
//!
//! ## 查询隐私（以及它做不到的事）
//!
//! `channel` 与 `inbox` 的键按天换桶，查询默认经一个已连接的对端转发一跳（[`privacy`]）。
//!
//! 残余风险：这两条措施把「某个 IP 关注某个频道」的推断压成「在持续观测、且已经知道目标频道的
//! 前提下，可以确认某 IP 在某天查过这个频道」。天桶把关联窗口压到一天，一跳代理把本端地址从最终
//! 解析节点上摘掉，但代理者本身知道谁找过它；代理与解析节点如果串通，两条信息合起来仍然能还原这
//! 次查询。查询不是不可关联的，只是关联成本被抬高了。
//!
//! ## 这里没有什么
//!
//! 没有消息路由、没有分片传输、没有链、没有 UI；bootstrap 列表的分发介质（DNS、IPFS、HTTP 镜像）
//! 也不在这里——只实现格式与校验。

mod admission;
pub mod bootstrap;
mod digest;
pub mod error;
pub mod key;
mod lookup;
pub mod node;
pub mod plan;
pub mod privacy;
pub mod quota;
pub mod record;
pub mod routing;
mod sign;

pub use bootstrap::{BootstrapList, Chain};
pub use error::DiscoveryError;
pub use key::{DayBucket, RecordKey, RecordKind};
pub use lookup::Resolution;
pub use node::{Discovery, JoinReport};
pub use plan::{DiscoveryPlan, DiscoveryStage};
pub use privacy::{LookupPolicy, LookupRoute};
pub use record::{Payload, Record};
pub use routing::SeedRoster;
pub use sign::Key;
