// SPDX-License-Identifier: GPL-3.0-or-later
//! 按落点分流的分片仓库。
//!
//! 分布计划给每一片选了一个节点，其中有些就是本端。自己的分片不该绕一圈网络回到自己身上，
//! 所以这里按落点分流：落在本端的进本地仓库，落在别处的走远端搬运。远端实现因此只需要处理
//! 「对端」，不用再判断「是不是我自己」。

use std::sync::Arc;

use async_trait::async_trait;
use meshline_core::NodeId;

use crate::{
    StorageError,
    shard::ShardDigest,
    store::{Held, ShardKey, ShardStore},
};

/// 一台节点自己的分片仓库 + 一条通往外部的搬运路径。
pub struct RoutedStore {
    local: NodeId,
    here: Arc<dyn ShardStore>,
    afar: Arc<dyn ShardStore>,
}

impl RoutedStore {
    /// 用本端标识、本地仓库与远端路径装配。
    #[must_use]
    pub fn new(local: NodeId, here: Arc<dyn ShardStore>, afar: Arc<dyn ShardStore>) -> Self {
        Self { local, here, afar }
    }

    /// 本端标识。
    #[must_use]
    pub const fn local(&self) -> NodeId {
        self.local
    }

    fn target(&self, node: &NodeId) -> &Arc<dyn ShardStore> {
        if *node == self.local {
            &self.here
        } else {
            &self.afar
        }
    }
}

#[async_trait]
impl ShardStore for RoutedStore {
    async fn put(&self, node: &NodeId, key: &ShardKey, bytes: &[u8]) -> Result<(), StorageError> {
        self.target(node).put(node, key, bytes).await
    }

    async fn get(
        &self,
        node: &NodeId,
        key: &ShardKey,
        expected: ShardDigest,
        shard_bytes: usize,
    ) -> Result<Option<Vec<u8>>, StorageError> {
        self.target(node)
            .get(node, key, expected, shard_bytes)
            .await
    }

    /// 本端那一支的答案：别人的分片不在本端仓库里，问它没有意义。
    fn survives_power_loss(&self) -> bool {
        self.here.survives_power_loss()
    }

    fn held(&self, owner: &NodeId) -> Option<Held> {
        self.here.held(owner)
    }

    /// 逐片问落到的那一支：本端的分片问本端仓库，别处的问对端签下的声明。
    fn holds_durably(&self, node: &NodeId, key: &ShardKey) -> bool {
        self.target(node).holds_durably(node, key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{InMemoryShardStore, shard::ShardDigest};

    fn node(byte: u8) -> NodeId {
        NodeId::from_bytes([byte; NodeId::LEN])
    }

    #[tokio::test]
    async fn shards_for_the_local_node_never_leave_it() {
        let here = Arc::new(InMemoryShardStore::new());
        let afar = Arc::new(InMemoryShardStore::new());
        let store = RoutedStore::new(node(1), here.clone(), afar.clone());
        let key = ShardKey::new(meshline_core::BlobId::from_bytes([7; 32]), 0, 0, 0);
        let bytes = b"a shard".to_vec();
        let digest = ShardDigest::of(&bytes);

        store.put(&node(1), &key, &bytes).await.expect("local put");
        assert_eq!(here.len().expect("len"), 1);
        assert_eq!(afar.len().expect("len"), 0, "nothing crossed the wire");
        assert_eq!(
            store.get(&node(1), &key, digest, 7).await.expect("get"),
            Some(bytes)
        );
    }

    #[test]
    fn durability_is_asked_of_the_store_the_shard_actually_landed_on() {
        let here = Arc::new(InMemoryShardStore::new());
        let afar = Arc::new(InMemoryShardStore::new());
        let store = RoutedStore::new(node(1), here, afar);
        let key = ShardKey::new(meshline_core::BlobId::from_bytes([4; 32]), 0, 0, 0);
        assert!(!store.holds_durably(&node(1), &key), "memory is not a disk");
        assert!(
            !store.holds_durably(&node(2), &key),
            "nor is a peer's table"
        );
        assert!(!store.survives_power_loss());
    }

    #[tokio::test]
    async fn shards_for_another_node_go_the_long_way() {
        let here = Arc::new(InMemoryShardStore::new());
        let afar = Arc::new(InMemoryShardStore::new());
        let store = RoutedStore::new(node(1), here.clone(), afar.clone());
        let key = ShardKey::new(meshline_core::BlobId::from_bytes([9; 32]), 0, 0, 1);
        let bytes = b"someone else's share".to_vec();

        store.put(&node(2), &key, &bytes).await.expect("remote put");
        assert_eq!(here.len().expect("len"), 0, "the local store stayed empty");
        assert_eq!(afar.len().expect("len"), 1);
    }
}
