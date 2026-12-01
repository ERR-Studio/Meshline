// SPDX-License-Identifier: GPL-3.0-or-later
//! DHT 的公开类型：错误、记录、保存结果、路由表快照，以及内部命令。
//!
//! 全部用 32 字节键与不透明字节值，没有一个字段指向记录语义。

use std::time::Duration;

use libp2p::{Multiaddr, PeerId};
use meshline_core::NodeId;
use tokio::sync::oneshot;

/// DHT 操作失败的方式。
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum DhtError {
    /// 驱动循环已经结束，句柄无法再下发任何操作。
    #[error("the DHT driver is no longer running")]
    Closed,
    /// 等待预算用完。
    #[error("DHT operation exceeded its budget")]
    Timeout,
    /// 路由表里没有任何已知对端，无法发起查询。
    #[error("no known peers in the routing table")]
    NoPeers,
    /// 请求被本地存储拒绝（值过大或记录池满）。
    #[error("the local record store refused the record: {reason}")]
    Refused {
        /// 拒绝原因。
        reason: &'static str,
    },
    /// 一跳代理查询失败。
    #[error("proxied lookup failed: {reason}")]
    Proxy {
        /// 失败原因。
        reason: &'static str,
    },
}

/// 一条从 DHT 取回的记录。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DhtRecord {
    /// 32 字节键。
    pub key: [u8; 32],
    /// 记录字节（已签名，尚未验证）。
    pub value: Vec<u8>,
    /// 发布者，若对端随记录一起提供。
    pub publisher: Option<NodeId>,
}

/// 入站记录的准入判断。
///
/// Kademlia 服务端会收到任何对端投来的记录。本 crate 不解析记录语义，所以由发现层提供这一格：
/// 返回 `false` 的记录不会进本地记录池——否则「谁都能往我的池子里灌」就成立了，而读取侧的验证
/// 保护不了容量。
pub trait Admission: Send + Sync {
    /// 是否接受一条入站记录。
    fn admit(&self, key: &[u8; 32], value: &[u8]) -> bool;
}

/// 一次保存的结果。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Publish {
    /// 记录已经写进本地记录池；写入失败会直接返回错误，所以这个字段恒为真，保留为可读的断言点。
    pub stored: bool,
    /// 记录已经写到了一部分对端上。没有任何对端时它是假的：记录留在本地，等路由表有对端后由
    /// Kademlia 的定期重投补上。这不是失败——bootstrap 全挂的节点本来就没有对端可写。
    pub replicated: bool,
}

/// 路由表的一个快照。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct RoutingView {
    /// 非空桶的数量。
    pub buckets: usize,
    /// 路由表里的对端总数。
    pub peers: usize,
}

/// 驱动循环执行的 DHT 操作。
pub(crate) enum DhtCommand {
    /// 把地址登记进路由表（地址里带 `/p2p/<peer>`）。
    Add(Vec<Multiaddr>),
    /// 登记完成后发起一次 bootstrap 查询。
    Bootstrap {
        /// 发起前路由表里已知的对端数。
        reply: oneshot::Sender<Result<usize, DhtError>>,
    },
    /// 保存一条记录。
    Put {
        /// 键。
        key: [u8; 32],
        /// 记录字节。
        value: Vec<u8>,
        /// 有效期。
        ttl: Duration,
        /// 结果。
        reply: oneshot::Sender<Result<Publish, DhtError>>,
    },
    /// 查询一条记录。
    Get {
        /// 键。
        key: [u8; 32],
        /// 结果；`None` 表示确定不存在。
        reply: oneshot::Sender<Result<Option<DhtRecord>, DhtError>>,
    },
    /// 只查本地记录池，不发起网络查询。
    Local {
        /// 键。
        key: [u8; 32],
        /// 结果。
        reply: oneshot::Sender<Option<DhtRecord>>,
    },
    /// 读路由表里的对端与地址。
    Peers {
        /// 结果。
        reply: oneshot::Sender<Vec<(NodeId, Vec<String>)>>,
    },
    /// 安装入站记录的准入判断。
    Admission(std::sync::Arc<dyn Admission>),
    /// 读路由表快照。
    View {
        /// 结果。
        reply: oneshot::Sender<RoutingView>,
    },
}

pub(crate) fn peer_node(peer: PeerId) -> Option<NodeId> {
    crate::identity::node_id_of(peer).ok()
}
