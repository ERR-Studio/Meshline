//! 生产装配：把本端标识、通道、联系人簿与密钥接成一个真实的存储面。
//!
//! 这一步只做接线，不做决策：落点集合来自联系人簿，身份关来自密钥与设备登记簿，配额来自配置。
//! 装配失败就让节点启动失败，不留一个「存储看起来在跑但其实没接」的状态。

use std::sync::Arc;

use meshline_core::NodeId;
use meshline_storage::{ErasurePolicy, QuotaConfig};
use meshline_transport::Channel;
use tokio::sync::Mutex;

use super::{ContactPeers, NodeAuth, StoragePlane};
use crate::contacts::ContactBook;
use crate::error::NodeError;
use crate::keystore::Keystore;
use crate::wire::ShardPort;

/// 按一台节点的真实材料装配存储面。`serving` 来自配置：只有启用了存储角色才对外承接别人的分片。
///
/// # Errors
///
/// 搬运线程起不来时返回错误。
pub fn for_node(
    local: NodeId,
    channel: Arc<dyn Channel>,
    contacts: Arc<Mutex<ContactBook>>,
    keystore: Arc<Keystore>,
    policy: Option<ErasurePolicy>,
    quota: QuotaConfig,
    serving: bool,
) -> Result<StoragePlane, NodeError> {
    let auth = NodeAuth::new(keystore, Arc::clone(&contacts));
    let peers = ContactPeers::new(local, Arc::clone(&contacts));
    let shard_port: Arc<dyn Channel> = Arc::new(ShardPort::new(channel));
    StoragePlane::distributed(local, shard_port, peers, auth, policy, quota, serving)
}
