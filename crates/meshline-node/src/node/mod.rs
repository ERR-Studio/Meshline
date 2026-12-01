//! 节点的装配与生命周期（规格「8. 组件关系」、`docs/ARCHITECTURE.md`）。
//!
//! 装配顺序是固定的，而且每一步都真装配：身份、联系人、存储服务、账本接缝、消息服务、传输
//! 通道、发现。任何一步不可用就启动失败——节点不在「少了一半服务但看起来正常」的状态下运行。
//!
//! 每一层只认接缝：消息服务拿到的是 `LedgerPort` 与 `BlobPort`，通道拿到的是 `Channel`。
//! 因此这里也是唯一知道具体实现的地方，其他 crate 都不需要认识节点。

mod start;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use meshline_core::{IdentityId, MessageId, NodeId};
use meshline_crypto::{ContactOffer, PrekeyBundle, SharedSecret};
use meshline_discovery::DiscoveryPlan;
use meshline_internet::InternetChannel;
use meshline_message::{Conversation, DirectChat, MessageService};
use tokio::sync::{Mutex, Notify, watch};
use tokio::task::JoinHandle;

use crate::config::{NodeConfig, RoleName};
use crate::contacts::ContactBook;
use crate::error::NodeError;
use crate::keystore::Keystore;
use crate::ledger::EmbeddedLedger;
use crate::roles::RoleConfig;
use crate::storage::StoragePlane;
use crate::wire::{InboxQueue, ObservedChannel};

pub(crate) mod discovery;

/// 等对端材料的预算。端到端测试与真实启动都用它，所以它必须够短、也够长。
pub const PEER_BUDGET: Duration = Duration::from_secs(10);

/// 一个所有者侧的频道。
pub(crate) struct HeldChannel {
    /// 频道密钥与纪元。
    pub(crate) channel: meshline_crypto::Channel,
    /// 订阅者清单，发送时按它取收件身份。
    pub(crate) conversation: Conversation,
}

/// 装配完成、正在服务的节点。
pub struct Node {
    pub(crate) config: NodeConfig,
    pub(crate) keystore: Keystore,
    pub(crate) offer: ContactOffer,
    pub(crate) local_node: NodeId,
    pub(crate) contacts: Mutex<ContactBook>,
    pub(crate) storage: Arc<StoragePlane>,
    pub(crate) ledger: Arc<EmbeddedLedger>,
    pub(crate) message: Mutex<MessageService>,
    pub(crate) channel: Arc<ObservedChannel<InternetChannel>>,
    pub(crate) inbox: Arc<InboxQueue>,
    pub(crate) chats: Mutex<BTreeMap<IdentityId, DirectChat>>,
    pub(crate) seals: Mutex<BTreeMap<IdentityId, Vec<Arc<SharedSecret>>>>,
    /// 还没取回的附件用它到达时那条会话的封装密钥钉住，握手换代不会把它挤掉。
    pub(crate) pinned_seals: Mutex<Vec<(meshline_core::BlobId, Arc<SharedSecret>)>>,
    pub(crate) bundles: Mutex<BTreeMap<IdentityId, PrekeyBundle>>,
    pub(crate) bundle_seen: Notify,
    pub(crate) ready: Mutex<Vec<IdentityId>>,
    pub(crate) ready_seen: Notify,
    pub(crate) channels: Mutex<BTreeMap<meshline_crypto::ChannelId, HeldChannel>>,
    pub(crate) subscriptions: Mutex<Vec<meshline_crypto::ChannelId>>,
    pub(crate) discovery: DiscoveryPlan,
    pub(crate) shutdown: watch::Sender<bool>,
    serving: Mutex<Option<JoinHandle<()>>>,
}

impl Node {
    /// 配置。
    #[must_use]
    pub fn config(&self) -> &NodeConfig {
        &self.config
    }

    /// 当前启用的角色，按固定顺序。
    #[must_use]
    pub fn roles(&self) -> RoleConfig {
        self.config.role_config()
    }

    /// 角色名，供启动日志与界面显示。
    #[must_use]
    pub fn role_names(&self) -> Vec<RoleName> {
        self.config.role_names()
    }

    /// 本端身份。
    #[must_use]
    pub fn identity(&self) -> IdentityId {
        self.keystore.identity().id()
    }

    /// 本端的通道标识。
    #[must_use]
    pub const fn node_id(&self) -> NodeId {
        self.local_node
    }

    /// 底层通道，供测试与诊断读取路径、中继使用次数。
    #[must_use]
    pub fn channel(&self) -> &InternetChannel {
        self.channel.inner()
    }

    /// 内容存放面。
    #[must_use]
    pub fn storage(&self) -> &Arc<StoragePlane> {
        &self.storage
    }

    /// 通道上出现过的全部字节。
    #[must_use]
    pub fn observations(&self) -> Vec<crate::wire::Observation> {
        self.channel.observations()
    }

    /// 账本接缝收到过的全部字节。
    #[must_use]
    pub fn ledger_observations(&self) -> Vec<Vec<u8>> {
        self.ledger.observed_frames()
    }

    /// 内容存放面收到过的全部密文。
    #[must_use]
    pub fn storage_observations(&self) -> Vec<Vec<u8>> {
        self.storage.observed()
    }

    /// 发现计划：bootstrap 在前（若可用），DHT 永远在。
    #[must_use]
    pub fn discovery_plan(&self) -> &DiscoveryPlan {
        &self.discovery
    }

    /// 停掉服务循环，等在途的一帧处理完。
    ///
    /// # Errors
    ///
    /// 服务循环 panic 时返回错误；正常退出返回 `Ok`。
    pub async fn shutdown(&self) -> Result<(), NodeError> {
        let _ = self.shutdown.send(true);
        let handle = self.serving.lock().await.take();
        if let Some(handle) = handle {
            handle.await.map_err(|_| NodeError::Malformed {
                what: "the serve loop ended abnormally",
            })?;
        }
        Ok(())
    }

    /// 服务循环是否还在跑。
    #[must_use]
    pub async fn is_serving(&self) -> bool {
        self.serving.lock().await.is_some()
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        let _ = self.shutdown.send(true);
    }
}

/// 本地时钟，毫秒。
#[must_use]
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

pub(crate) fn random_nonce() -> Result<[u8; 16], NodeError> {
    let mut nonce = [0_u8; 16];
    getrandom::fill(&mut nonce).map_err(|_| NodeError::Malformed {
        what: "the operating system random source is unavailable",
    })?;
    Ok(nonce)
}

/// 一个新的消息编号。
pub(crate) fn message_id() -> Result<MessageId, NodeError> {
    let mut bytes = [0_u8; MessageId::LEN];
    getrandom::fill(&mut bytes).map_err(|_| NodeError::Malformed {
        what: "the operating system random source is unavailable",
    })?;
    Ok(MessageId::from_bytes(bytes))
}
