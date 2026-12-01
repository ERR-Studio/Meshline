// SPDX-License-Identifier: GPL-3.0-or-later
//! 内容存放接缝：把消息服务交给 `BlobPort` 的附件密文放进真正的存储服务。
//!
//! 消息服务交给这里的是**已经封好的字节**（`meshline-message` 用会话钥匙封装过），所以节点
//! 不再自己加一层加密：`Ciphertext` 从「调用方声明这些字节已是密文」的入口进来，纠删编码只作用
//! 于它（`C-STO-2`、`C-SEC-5`）。
//!
//! 分片落在哪些节点由 `meshline-storage` 的 rendezvous 分布决定；节点只提供候选集合
//! （[`ContactPeers`]）。落点在本端的分片进本地仓库（配了数据目录就是盘上），落在别处的经
//! [`RemoteShardStore`] 走通道搬过去——`durable` 因此是**一次写入的真实结果**：每一片要么在
//! 本端盘上，要么落在对端签下过「已落盘」的那一片上。

pub mod assembly;
mod auth;
mod blob;
mod bridge;
mod inbound;
mod local;
mod objects;
mod peers;
mod tuning;

pub use auth::NodeAuth;
pub use blob::StorageHandle;
pub use local::LocalShards;
pub use peers::ContactPeers;
pub use tuning::{quota_for, seed_of};

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use meshline_core::NodeId;
use meshline_storage::{
    ContentBlobIds, ErasurePolicy, FileManifests, PeerAuth, PeerSet, QuotaConfig, ReedSolomon,
    RemoteShardStore, ReplySink, RequestPolicy, RoutedStore, ShardServer, ShardService,
    StorageService,
};
use meshline_transport::Channel;

use crate::error::NodeError;
use bridge::AsyncBridge;

/// 内容存放面。
pub struct StoragePlane {
    service: Arc<StorageService>,
    fixed_policy: Option<ErasurePolicy>,
    shards: Arc<LocalShards>,
    /// 分片按落点分流的那一层；`durable` 靠它逐片问「这一片落在什么样的仓库里」。
    routed: Option<Arc<RoutedStore>>,
    remote: Option<Arc<RemoteShardStore>>,
    /// 承接别人的分片：有界服务池，不在分拣循环上。
    server: Option<Arc<ShardServer>>,
    bridge: AsyncBridge,
    /// 远端分片搬运的策略：整份对象的兜底期限由它和分片数一起算出来。
    remote_policy: RequestPolicy,
    durable: AtomicBool,
    stored: Mutex<Vec<Vec<u8>>>,
}

impl StoragePlane {
    /// 用注入的存储服务装配。注入的实现（测试里的进程内集群）自己负责把分片放到别处。
    ///
    /// # Errors
    ///
    /// 搬运线程起不来时返回错误。
    pub fn new(
        service: Arc<StorageService>,
        fixed_policy: Option<ErasurePolicy>,
    ) -> Result<Self, NodeError> {
        Ok(Self {
            service,
            fixed_policy,
            shards: LocalShards::memory(),
            routed: None,
            remote: None,
            // 注入的存储面没有通道，也就不可能有入站分片请求。
            server: None,
            bridge: AsyncBridge::new("meshline-storage")?,
            remote_policy: RequestPolicy::BOUNDED,
            durable: AtomicBool::new(false),
            stored: Mutex::new(Vec::new()),
        })
    }

    /// 一台节点的真实存储面：本端仓库 + 经通道搬去对端的分片。
    ///
    /// `root` 有值时本端分片落盘（重启之后还在）；没有值就退回进程内的表。`requests` 是把分片
    /// 发出去的通道，`replies` 是把回执发回去的那一条——两者都是同一底层链路的外壳，只是节点帧
    /// 的用途不同。
    ///
    /// # Errors
    ///
    /// 搬运线程起不来、或分片目录打不开时返回错误。
    #[allow(clippy::too_many_arguments)]
    pub fn distributed(
        local: NodeId,
        requests: Arc<dyn Channel>,
        replies: Arc<dyn ReplySink>,
        peers: Arc<dyn PeerSet>,
        auth: Arc<dyn PeerAuth>,
        fixed_policy: Option<ErasurePolicy>,
        quota: QuotaConfig,
        serving: bool,
        root: Option<PathBuf>,
    ) -> Result<Self, NodeError> {
        // 清单和分片是一件事的两半：分片在盘上而清单不在，对象等于丢了。两者同一个仓库根。
        let manifests = match &root {
            Some(root) => Some(Arc::new(
                FileManifests::open(FileManifests::beside(root)).map_err(NodeError::Storage)?,
            )),
            None => None,
        };
        let shards = match root {
            Some(root) => LocalShards::disk(root)?,
            None => LocalShards::memory(),
        };
        let here: Arc<dyn meshline_storage::ShardStore> = shards.clone();
        let remote_policy = RequestPolicy::BOUNDED;
        let remote = RemoteShardStore::new(local, requests, Arc::clone(&auth), remote_policy);
        // 只有在配置里真的启用了存储角色，才对外承接别人的分片（`C-ROLE-3`、`C-STO-1`）。
        // 客户端仍然把自己的分片送出去，只是不接受陌生人的——并且明确回一条拒绝，不装死。
        let endpoint = Arc::new(ShardService::new(Arc::clone(&here), auth, quota, serving));
        let server = Some(ShardServer::new(endpoint, replies));
        let afar: Arc<dyn meshline_storage::ShardStore> = remote.clone();
        let routed = Arc::new(RoutedStore::new(local, here, afar));
        let service = StorageService::with_peers(
            Arc::new(ReedSolomon::new()),
            Arc::clone(&routed) as Arc<dyn meshline_storage::ShardStore>,
            Arc::new(ContentBlobIds::new()),
            peers,
            seed_of(local),
        );
        let service = Arc::new(match manifests {
            Some(files) => service.with_persisted_manifests(files),
            None => service,
        });
        Ok(Self {
            service,
            fixed_policy,
            shards,
            routed: Some(routed),
            remote: Some(remote),
            server,
            bridge: AsyncBridge::new("meshline-storage")?,
            remote_policy,
            durable: AtomicBool::new(false),
            stored: Mutex::new(Vec::new()),
        })
    }

    /// 最近一次写入的分片是否都落在**活得过重启**的仓库里。
    ///
    /// 构造参数不影响它，配置也不影响它。判据是逐片的：本端的分片问本端仓库（盘上就答真），
    /// 别处的分片问对端——只认它在回执里签下的持久性声明。协议里没有声明的地方一律答假：
    /// 这一条宁可保守，也不拿一句「已持久」去换一次丢数据。
    #[must_use]
    pub fn is_durable(&self) -> bool {
        self.durable.load(Ordering::Relaxed)
    }

    /// 这个存储面是否对外承接别人的分片。
    #[must_use]
    pub fn serves_shards(&self) -> bool {
        self.server
            .as_ref()
            .is_some_and(|server| server.service().is_serving())
    }

    /// 本端分片仓库（对端推来的分片也落在这里）。
    #[must_use]
    pub const fn shards(&self) -> &Arc<LocalShards> {
        &self.shards
    }

    /// 底层的存储服务。
    #[must_use]
    pub const fn service(&self) -> &Arc<StorageService> {
        &self.service
    }

    /// 已经交给存储服务的全部密文。
    #[must_use]
    pub fn observed(&self) -> Vec<Vec<u8>> {
        self.stored
            .lock()
            .map(|stored| stored.clone())
            .unwrap_or_default()
    }
}
