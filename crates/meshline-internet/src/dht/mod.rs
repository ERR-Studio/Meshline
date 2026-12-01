// SPDX-License-Identifier: GPL-3.0-or-later
//! DHT 的网络面：Kademlia 行为、记录存取句柄，以及一跳代理查询协议。
//!
//! 本模块只负责「把一段字节放进 256 位 XOR 键空间再取回来」，不认识任何记录类型的语义：
//! 记录怎么签名、键怎么派生、bootstrap 列表怎么验证，全部在 `meshline-discovery`（ADR-0012）。
//! 这条边界让 Kademlia 的线协议与发现策略互不牵连（`C-EXT-1`）。
//!
//! 三个公开面：
//!
//! - [`DhtHandle`]：装配层拿到的句柄。存取、路由表视图、已知对端都在这里。
//! - [`DhtConfig`]：k=20、α=3、查询超时等 ADR-0012 参数。
//! - 一跳代理查询协议 `/meshline/discovery-lookup/1.0.0`：请求方把键交给一个**已建立连接**的
//!   对端，由它代为查询。DHT 的最终解析节点看到的是转发者的地址，请求方自己的地址不出现在
//!   查询路径上。这是 ADR-0012 第 4 节要求的默认行为，不是可选项。

mod config;
mod driver;
mod frame;
mod handle;
mod lookup;
mod peers;
mod proxy;
mod queries;
mod switch;
mod types;

pub use config::{DhtConfig, DhtMode};
pub use handle::DhtHandle;
pub(crate) use switch::DhtSwitch;
pub use types::{Admission, DhtError, DhtRecord, Publish, RoutingView};

pub(crate) use proxy::lookup_protocol;
pub(crate) use switch::terminal_peer;
pub(crate) use types::DhtCommand;
