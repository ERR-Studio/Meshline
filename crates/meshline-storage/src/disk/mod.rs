// SPDX-License-Identifier: GPL-3.0-or-later
//! 盘上分片仓库（`C-STO-5`：节点丢失之外，还要活过一次重启）。
//!
//! 进程内表能让跨节点分布成立，却让「已持久」变成一句谎话：重启即失的分片配不上任何耐久
//! 承诺。这里把本端那一份分片真正写到盘上，并让配额记账跟着盘一起活下来。
//!
//! 三层分工：
//!
//! - `paths`：路径怎么从寻址键推出来，以及反方向读回寻址键。
//! - `layout`：「临时名 → fsync → rename → fsync 目录」的原子发布，和目录项的落盘。
//! - `scan`：启动时把盘上的分片数一遍，顺带清掉上次的临时文件。
//! - `store`：`ShardStore` 的落盘实现与账本。
//! - `manifests`：对象清单也落到盘上，键是对象标识——分片活了而清单没活，等于对象丢了。
//!
//! 崩溃之后盘上只有两种样子：旧的完整分片，或者什么都没有。临时文件既不会被当成分片读到，
//! 也不会计入配额。

mod accounting;
mod core;
pub(crate) mod layout;
mod manifests;
mod paths;
mod scan;
mod store;

pub use manifests::FileManifests;
pub use store::FileShardStore;
