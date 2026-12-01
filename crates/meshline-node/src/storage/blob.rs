//! `BlobPort`：消息服务放附件的那条同步接缝，以及它到 async 搬运的桥。
//!
//! 同步签名是消息服务的既定形状（`BlobPort::put` / `get` 不是 async），所以这里经
//! [`AsyncBridge`] 把活交给搬运线程：调用方阻塞在一根普通线程上，运行时里的服务循环照常跑。

use std::sync::Arc;

use meshline_core::BlobId;
use meshline_message::{BlobError, BlobPort, SealedBytes};
use meshline_storage::{Ciphertext, StorageError, object_budget};

use super::StoragePlane;

impl BlobPort for StoragePlane {
    fn put(&self, ciphertext: &SealedBytes) -> Result<BlobId, BlobError> {
        let bytes = ciphertext.as_bytes().to_vec();
        if let Ok(mut stored) = self.stored.lock() {
            stored.push(bytes.clone());
        }
        let policy = self.policy_for(bytes.len());
        let shards = shard_count(policy);
        let budget = object_budget(self.remote_policy, bytes.len() as u64, shards);
        let sealed = Ciphertext::from_sealed_bytes(bytes);
        let service = Arc::clone(&self.service);
        let manifest = self
            .bridge
            .run(budget, async move {
                service.store_ciphertext(&sealed, policy).await
            })
            .and_then(|result| result)
            .map_err(storage_error)?;
        self.record(Some(&manifest));
        Ok(manifest.blob)
    }

    fn get(&self, id: &BlobId) -> Result<Option<SealedBytes>, BlobError> {
        let service = Arc::clone(&self.service);
        let id = *id;
        let (len, shards) = self.extent(&id);
        let budget = object_budget(self.remote_policy, len, shards);
        let ciphertext = self
            .bridge
            .run(
                budget,
                async move { service.retrieve_ciphertext(&id).await },
            )
            .and_then(|result| result)
            .map_err(storage_error)?;
        Ok(ciphertext.map(|ciphertext| SealedBytes::from_sealed(ciphertext.as_bytes().to_vec())))
    }
}

fn shard_count(policy: meshline_storage::ErasurePolicy) -> u32 {
    u32::from(policy.data_shards()) + u32::from(policy.parity_shards())
}

fn storage_error(error: StorageError) -> BlobError {
    BlobError::Rejected {
        reason: storage_reason(&error),
    }
}

fn storage_reason(error: &StorageError) -> &'static str {
    match error {
        StorageError::Placement { .. } => "not enough storage peers for a recoverable layout",
        StorageError::NotEnoughNodes { .. } => "not enough storage peers for a recoverable layout",
        StorageError::InvalidPolicy { .. } => "the erasure policy is invalid",
        StorageError::ThresholdNotMet { .. } => "too few shards could be read back",
        StorageError::Unreachable { .. } => "a storage peer could not be reached",
        StorageError::Refused { .. } => "a storage peer refused the shard",
        StorageError::Untrusted { .. } => "a storage peer is not trusted",
        StorageError::DigestMismatch { .. } => "a shard did not match its digest",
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
