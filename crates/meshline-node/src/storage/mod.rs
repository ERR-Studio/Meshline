//! 内容存放接缝：把消息服务交给 `BlobPort` 的附件密文放进真正的存储服务。
//!
//! 消息服务交给这里的是**已经封好的字节**（`meshline-message` 用会话钥匙封装过），所以节点
//! 不再自己加一层加密：`Ciphertext` 从「调用方声明这些字节已是密文」的入口进来，纠删编码只作用
//! 于它（`C-STO-2`、`C-SEC-5`）。
//!
//! 分片落在哪些节点由 `meshline-storage` 的 rendezvous 分布决定；节点只提供候选集合
//! （[`ContactPeers`]）。落点在本端的分片进本地仓库，落在别处的经 [`RemoteShardStore`] 走通道
//! 搬过去——`durable` 因此是**一次写入的真实结果**，不是构造时写死的常量。

pub mod assembly;
mod auth;
mod blob;
mod bridge;
mod inbound;
mod objects;
mod peers;
mod tuning;

pub use auth::NodeAuth;
pub use blob::StorageHandle;
pub use peers::ContactPeers;
pub use tuning::{quota_for, seed_of};

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use meshline_core::NodeId;
use meshline_storage::{
    ContentBlobIds, ErasurePolicy, InMemoryShardStore, PeerAuth, PeerSet, QuotaConfig, ReedSolomon,
    RemoteShardStore, RequestPolicy, RoutedStore, ShardService, StorageService,
};
use meshline_transport::Channel;

use crate::error::NodeError;
use bridge::AsyncBridge;

/// 一次同步接缝上的搬运最多等多久。
///
/// 一个对象有很多片，每片自己有 [`RequestPolicy::BOUNDED`] 的预算；这是整份对象的兜底上界，
/// 超过它就说明搬运线程出了问题而不是对端慢。
const BLOB_BUDGET: Duration = Duration::from_secs(30);

/// 内容存放面。
pub struct StoragePlane {
    service: Arc<StorageService>,
    fixed_policy: Option<ErasurePolicy>,
    local: Option<NodeId>,
    shards: Arc<InMemoryShardStore>,
    remote: Option<Arc<RemoteShardStore>>,
    endpoint: Option<Arc<ShardService>>,
    bridge: AsyncBridge,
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
            local: None,
            shards: Arc::new(InMemoryShardStore::new()),
            remote: None,
            // 注入的存储面没有通道，也就不可能有入站分片请求。
            endpoint: None,
            bridge: AsyncBridge::new("meshline-storage")?,
            durable: AtomicBool::new(false),
            stored: Mutex::new(Vec::new()),
        })
    }

    /// 一台节点的真实存储面：本端仓库 + 经通道搬去对端的分片。
    ///
    /// 写入能否算「已持久」不取决于这里的参数，而取决于每一次写入有没有被对端确认：`durable`
    /// 在 [`Self::store_ciphertext`] 收尾时按实际结果改写。没有联系人的节点写不进去，因为分布
    /// 计划凑不出两个有地方的节点（`C-STO-3`：对象不得只存在于一个节点）。
    ///
    /// # Errors
    ///
    /// 搬运线程起不来时返回错误。
    pub fn distributed(
        local: NodeId,
        channel: Arc<dyn Channel>,
        peers: Arc<dyn PeerSet>,
        auth: Arc<dyn PeerAuth>,
        fixed_policy: Option<ErasurePolicy>,
        quota: QuotaConfig,
        serving: bool,
    ) -> Result<Self, NodeError> {
        let shards = Arc::new(InMemoryShardStore::new());
        let here: Arc<dyn meshline_storage::ShardStore> = shards.clone();
        let remote =
            RemoteShardStore::new(local, channel, Arc::clone(&auth), RequestPolicy::BOUNDED);
        // 只有在配置里真的启用了存储角色，才对外承接别人的分片（`C-ROLE-3`、`C-STO-1`）。
        // 客户端仍然把自己的分片送出去，只是不接受陌生人的——并且明确回一条拒绝，不装死。
        let endpoint = Some(Arc::new(ShardService::new(
            Arc::clone(&here),
            auth,
            quota,
            serving,
        )));
        let afar: Arc<dyn meshline_storage::ShardStore> = remote.clone();
        let routed = Arc::new(RoutedStore::new(local, here, afar));
        let service = Arc::new(StorageService::with_peers(
            Arc::new(ReedSolomon::new()),
            routed,
            Arc::new(ContentBlobIds::new()),
            peers,
            seed_of(local),
        ));
        Ok(Self {
            service,
            fixed_policy,
            local: Some(local),
            shards,
            remote: Some(remote),
            endpoint,
            bridge: AsyncBridge::new("meshline-storage")?,
            durable: AtomicBool::new(false),
            stored: Mutex::new(Vec::new()),
        })
    }

    /// 最近一次写入的分片是否都落在**活得过重启**的仓库里。
    ///
    /// 构造参数不影响它，配置也不影响它。对端确认只说明「收到了」；协议里没有对端的持久性
    /// 声明，而对端的内存就是丢失，所以只要有一片在别处，答案就是 `false`——直到分片真的落盘、
    /// 并且对端能声明自己也落了盘。这一条宁可保守，也不拿一句「已持久」去换一次丢数据。
    #[must_use]
    pub fn is_durable(&self) -> bool {
        self.durable.load(Ordering::Relaxed)
    }

    /// 这个存储面是否对外承接别人的分片。
    #[must_use]
    pub fn serves_shards(&self) -> bool {
        self.endpoint
            .as_ref()
            .is_some_and(|endpoint| endpoint.is_serving())
    }

    /// 本端分片仓库（对端推来的分片也落在这里）。
    #[must_use]
    pub const fn shards(&self) -> &Arc<InMemoryShardStore> {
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
