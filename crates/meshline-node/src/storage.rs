//! 内容存放接缝：把消息服务交给 `BlobPort` 的附件密文放进真正的存储服务。
//!
//! 消息服务交给这里的是**已经封好的字节**（`meshline-message` 用会话钥匙封装过），所以节点
//! 不再自己加一层加密：`Ciphertext` 从「调用方声明这些字节已是密文」的入口进来，纠删编码只作用
//! 于它（`C-STO-2`、`C-SEC-5`）。
//!
//! 分片落在哪些节点由 `meshline-storage` 的 rendezvous 分布决定；节点只提供候选集合。

use std::sync::{Arc, Mutex};

use meshline_core::{BlobId, NodeId};
use meshline_message::{BlobError, BlobPort, SealedBytes};
use meshline_storage::{Ciphertext, ErasurePolicy, NodeCapacity, StorageService, policy_for_size};

/// 内容存放面。
pub struct StoragePlane {
    service: Arc<StorageService>,
    fixed_policy: Option<ErasurePolicy>,
    durable: bool,
    stored: Mutex<Vec<Vec<u8>>>,
}

impl StoragePlane {
    /// 用注入的存储服务装配。注入的实现（测试、或将来的持久化后端）负责把分片真正放到别处。
    #[must_use]
    pub fn new(service: Arc<StorageService>, fixed_policy: Option<ErasurePolicy>) -> Self {
        Self {
            service,
            fixed_policy,
            durable: true,
            stored: Mutex::new(Vec::new()),
        }
    }

    /// 一台节点自己的存储面：候选节点是它自己和已知的存储对端。
    ///
    /// **这个存储面不写盘，也不把分片送到对端。** `StorageService::in_memory` 只把分片放进本进程的
    /// 映射表，重启即失，对端什么也收不到——那恰好是 `C-STO-3` 禁止的「对象只存在于一个节点」。
    /// 所以它标记为不可持久：写入会明确失败并说明欠账，而不是先报成功再丢数据。
    ///
    /// 等到 `meshline-storage` 的持久化、网络化分片后端落地，这个构造函数换成那个后端；在那之前
    /// 只有装配层注入的存储面（测试里的进程内集群）才会接受写入。
    #[must_use]
    pub fn local(node: NodeId, peers: &[NodeId], fixed_policy: Option<ErasurePolicy>) -> Self {
        let mut nodes = vec![NodeCapacity::unlimited(node)];
        nodes.extend(peers.iter().map(|peer| NodeCapacity::unlimited(*peer)));
        Self {
            service: Arc::new(StorageService::in_memory(nodes, storage_seed(node))),
            fixed_policy,
            durable: false,
            stored: Mutex::new(Vec::new()),
        }
    }

    /// 这个存储面是否承诺把它们送达别处的节点并保留下来。
    #[must_use]
    pub const fn is_durable(&self) -> bool {
        self.durable
    }

    /// 底层的存储服务。
    #[must_use]
    pub fn service(&self) -> &Arc<StorageService> {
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

    /// 取回一份密文，不附带任何解密。
    ///
    /// # Errors
    ///
    /// 对象不存在时返回 `Ok(None)`；分片搬运或重建失败时返回错误。
    pub fn ciphertext(&self, id: &BlobId) -> Result<Option<Ciphertext>, BlobError> {
        self.require_durable()?;
        self.service
            .retrieve_ciphertext(id)
            .map_err(|error| BlobError::Rejected {
                reason: storage_reason(&error),
            })
    }

    fn require_durable(&self) -> Result<(), BlobError> {
        if self.durable {
            Ok(())
        } else {
            Err(BlobError::Unavailable {
                pending: "a durable, network-backed shard store (meshline-storage backend); the \
                          in-process store loses shards on restart and sends nothing to peers",
            })
        }
    }

    fn policy_for(&self, len: usize) -> ErasurePolicy {
        self.fixed_policy
            .unwrap_or_else(|| policy_for_size(len as u64))
    }
}

impl BlobPort for StoragePlane {
    fn put(&self, ciphertext: &SealedBytes) -> Result<BlobId, BlobError> {
        self.require_durable()?;
        if let Ok(mut stored) = self.stored.lock() {
            stored.push(ciphertext.as_bytes().to_vec());
        }
        let sealed = Ciphertext::from_sealed_bytes(ciphertext.as_bytes().to_vec());
        let policy = self.policy_for(sealed.len());
        let manifest = self
            .service
            .store_ciphertext(&sealed, policy)
            .map_err(storage_error)?;
        Ok(manifest.blob)
    }

    fn get(&self, id: &BlobId) -> Result<Option<SealedBytes>, BlobError> {
        let Some(ciphertext) = self.ciphertext(id)? else {
            return Ok(None);
        };
        Ok(Some(SealedBytes::from_sealed(
            ciphertext.as_bytes().to_vec(),
        )))
    }
}

fn storage_seed(node: NodeId) -> u64 {
    let mut seed = [0_u8; 8];
    seed.copy_from_slice(&node.as_bytes()[..8]);
    u64::from_le_bytes(seed)
}

fn storage_error(error: meshline_storage::StorageError) -> BlobError {
    BlobError::Rejected {
        reason: storage_reason(&error),
    }
}

fn storage_reason(error: &meshline_storage::StorageError) -> &'static str {
    match error {
        meshline_storage::StorageError::Placement { .. } => {
            "not enough storage peers for a recoverable layout"
        }
        meshline_storage::StorageError::InvalidPolicy { .. } => "the erasure policy is invalid",
        meshline_storage::StorageError::ThresholdNotMet { .. } => {
            "too few shards could be read back"
        }
        _ => "the storage service refused the object",
    }
}

/// 递给消息服务的句柄：让节点自己也能看到存储面收到了什么。
pub struct StorageHandle(pub Arc<StoragePlane>);

impl BlobPort for StorageHandle {
    fn put(&self, ciphertext: &SealedBytes) -> Result<BlobId, BlobError> {
        self.0.put(ciphertext)
    }

    fn get(&self, id: &BlobId) -> Result<Option<SealedBytes>, BlobError> {
        self.0.get(id)
    }
}
