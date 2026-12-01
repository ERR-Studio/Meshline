//! 落点集合：本端自己，加上联系人簿里此刻仍有授权设备的对端。
//!
//! 这是一个**每次写入都重新算**的视图，而不是启动时拍下的一张表：联系人是在运行期换来的，一台
//! 设备也可能在运行期被吊销。把一个已吊销的接触点留在落点表里，写进去的分片就再也没人认领。

use std::sync::Arc;

use async_trait::async_trait;
use meshline_core::NodeId;
use meshline_storage::{NodeCapacity, PeerSet};
use tokio::sync::Mutex;

use crate::contacts::ContactBook;

/// 按联系人簿结算的落点集合。
pub struct ContactPeers {
    local: NodeId,
    contacts: Arc<Mutex<ContactBook>>,
}

impl ContactPeers {
    /// 用本端标识与联系人簿装配。
    #[must_use]
    pub fn new(local: NodeId, contacts: Arc<Mutex<ContactBook>>) -> Arc<Self> {
        Arc::new(Self { local, contacts })
    }
}

#[async_trait]
impl PeerSet for ContactPeers {
    async fn nodes(&self) -> Vec<NodeCapacity> {
        let book = self.contacts.lock().await;
        let mut nodes = vec![NodeCapacity::unlimited(self.local)];
        for contact in book.contacts() {
            if contact.registry.authorized_devices().next().is_none() {
                continue;
            }
            nodes.push(NodeCapacity::unlimited(contact.node));
        }
        nodes
    }
}
