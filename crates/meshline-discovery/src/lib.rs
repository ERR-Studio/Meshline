//! # meshline-discovery
//!
//! bootstrap 节点列表与 DHT 路由。对应规格「节点发现」：两条路径都必须存在，启动时优先用
//! bootstrap 拿初始 peer，之后靠 DHT 持续发现并维护路由表；部分 bootstrap 不可用时仍须能
//! 入网。
//!
//! 具体 DHT 算法与 bootstrap 列表的分发、更新、轮换尚未确定（规格 §9 第 11 项），因此本
//! crate 只固定发现的阶段顺序与列表解析，不实现路由算法。

pub mod bootstrap;
pub mod plan;

pub use bootstrap::BootstrapList;
pub use plan::{DiscoveryPlan, DiscoveryStage};
