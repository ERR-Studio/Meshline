// SPDX-License-Identifier: GPL-3.0-or-later
//! 分片到存储节点的搬运接缝。
//!
//! 这是真实传输接管的地方：远端实现把分片交给 [`meshline_transport::Channel`] 另一头的节点，
//! 本 crate 只定义「把一段字节交给某个节点、再取回来」这两件事。trait 是 async 的，因为真正的
//! 搬运要等链路——同步签名会逼着实现方在某处阻塞运行时。
//!
//! 这里**故意没有删除方法**：规格 C-MSG-4 禁止服务端撤回与远程擦除，软删除只改本端可见性并
//! 留链上痕迹。分片一旦离开本端，就不存在从本端召回它的入口。线上协议里保留了一个删除用途
//! 只为了让对端能明确拒绝它，见 [`crate::remote`]。

use async_trait::async_trait;
use meshline_core::{BlobId, NodeId};

use crate::{StorageError, shard::ShardDigest};

/// 一个分片的寻址键：对象标识 + 清单世代 + 条带 + 条带内序号。
///
/// 世代是改参的必需品：新清单若沿用旧键，就会原地覆盖旧清单引用的分片，ADR-0005 要求的
/// 保留期也就成了空话。有了世代，旧分片集合在宽限期内始终可按旧清单原样读回。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct ShardKey {
    /// 对象标识。
    pub blob: BlobId,
    /// 清单世代；第一次写入是 0，每改参一次加一。
    pub generation: u32,
    /// 条带序号。
    pub stripe: u16,
    /// 条带内的分片序号。
    pub index: u16,
}

impl ShardKey {
    /// 构造一个寻址键。
    #[must_use]
    pub const fn new(blob: BlobId, generation: u32, stripe: u16, index: u16) -> Self {
        Self {
            blob,
            generation,
            stripe,
            index,
        }
    }
}

/// 一个所有者在一个仓库里占用的量。
///
/// 配额按所有者记账，而记账必须与**实际持有的字节**一致：落盘的仓库能给出这份量，重启之后
/// 依然给得出同一个数；内存仓库只能给出此刻表里的大小。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Held {
    /// 已持有的字节数。
    pub bytes: u64,
    /// 已持有的分片数。
    pub shards: u32,
}

impl Held {
    /// 一片都没有。
    pub const EMPTY: Self = Self {
        bytes: 0,
        shards: 0,
    };
}

/// 分片搬运边界。
#[async_trait]
pub trait ShardStore: Send + Sync {
    /// 把一个分片放到某个节点。
    ///
    /// 落盘的仓库在返回 `Ok` 之前已经 fsync 并发布：返回成功就是「重启之后还在」。fsync 失败
    /// 必须返回错误，不允许把一次没落盘的写入说成成功。
    ///
    /// # Errors
    ///
    /// 链路不可达、节点拒绝、本地队列写满或字节没能落盘时返回错误。
    async fn put(&self, node: &NodeId, key: &ShardKey, bytes: &[u8]) -> Result<(), StorageError>;

    /// 从某个节点取回一个分片；该节点上没有这个分片时返回 `Ok(None)`。
    ///
    /// `expected` 是清单里那一片的摘要，取回的字节必须与它相符。摘要由**调用方**给出而不是由
    /// 对端自称，所以对端无法用一段自洽的错误字节换取读取路径的信任。
    ///
    /// `shard_bytes` 是清单里这一片的大小：远端实现按它给回执留传输预算，而不是按请求的大小。
    ///
    /// # Errors
    ///
    /// 链路不可达、读失败，或取回的字节与 `expected` 不符时返回错误。
    async fn get(
        &self,
        node: &NodeId,
        key: &ShardKey,
        expected: ShardDigest,
        shard_bytes: usize,
    ) -> Result<Option<Vec<u8>>, StorageError>;

    /// 这个仓库里的分片能不能活过一次**非正常掉电**。
    ///
    /// `durable` 这个字段的含义就是它：进程重启不算数（写完之后一次 `sync_all` 谁都能做到），
    /// 算数的是掉电之后分片还在、而且目录里还认得它。答真的一方在回执里对每个推来分片的人签
    /// 「已持久」；签不出的平台要答假——见 `FileShardStore` 与 B15。
    ///
    /// 默认是假的，而且**只有实现方自己知道**：远端仓库要替对端回答，靠的是对端在回执里签下的
    /// 持久性声明，而不是本端的猜测。
    fn survives_power_loss(&self) -> bool {
        false
    }

    /// 这个仓库为一个所有者实际持有的字节数与片数；实现答不出时给 `None`。
    ///
    /// 配额用它把记账对齐到真实持有量：重启之后第一次收到这个对端的写入时，账本从仓库里读出
    /// 事实，而不是从零开始。
    fn held(&self, _owner: &NodeId) -> Option<Held> {
        None
    }

    /// `node` 上的这一片是否**已知**落在活得过掉电的仓库里。
    ///
    /// 这是 `durable` 的唯一依据：本端仓库看自己的持久性，远端仓库看对端在回执里签下的声明。
    /// 答不出来就是 `false`——宁可保守，也不拿一句「已持久」去换一次丢数据。
    fn holds_durably(&self, _node: &NodeId, _key: &ShardKey) -> bool {
        false
    }
}
