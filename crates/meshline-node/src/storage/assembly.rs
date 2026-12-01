// SPDX-License-Identifier: GPL-3.0-or-later
//! 生产装配：把本端标识、通道、联系人簿与密钥接成一个真实的存储面。
//!
//! 这一步只做接线，不做决策：落点集合来自联系人簿，身份关来自密钥与设备登记簿，配额、编码参数
//! 与分片目录都来自配置。装配失败就让节点启动失败，不留一个「存储看起来在跑但其实没接」的状态。

use std::sync::Arc;

use meshline_core::NodeId;
use meshline_transport::Channel;
use tokio::sync::Mutex;

use super::{ContactPeers, NodeAuth, StoragePlane, quota_for};
use crate::config::NodeConfig;
use crate::contacts::ContactBook;
use crate::error::NodeError;
use crate::keystore::Keystore;
use crate::wire::{ReplyPort, ShardPort};

/// 按一台节点的真实材料装配存储面。
///
/// 三件事都从配置来：`storage.enabled` 决定是否对外承接别人的分片（`C-ROLE-3`、`C-STO-1`），
/// `storage.capacity_gib` 决定单对端配额，`node.data_dir` 决定本端分片落在哪个目录（有目录就是
/// 盘上，没有就是只在进程里活着的表）。
///
/// # Errors
///
/// 搬运线程起不来、编码参数不合法或分片目录打不开时返回错误。
pub fn for_node(
    local: NodeId,
    channel: Arc<dyn Channel>,
    contacts: Arc<Mutex<ContactBook>>,
    keystore: Arc<Keystore>,
    config: &NodeConfig,
) -> Result<StoragePlane, NodeError> {
    let auth = NodeAuth::new(keystore, Arc::clone(&contacts));
    let peers = ContactPeers::new(local, Arc::clone(&contacts));
    let replies = ReplyPort::new(Arc::clone(&channel));
    let shard_port: Arc<dyn Channel> = Arc::new(ShardPort::new(channel));
    StoragePlane::distributed(
        local,
        shard_port,
        replies,
        peers,
        auth,
        config.erasure_policy_for_profile()?,
        quota_for(config.storage.capacity_gib),
        config.storage.enabled,
        config.node.shards_dir(),
    )
}
