//! 节点的装配与生命周期（规格「8. 组件关系」、`docs/ARCHITECTURE.md`）。
//!
//! 装配顺序是固定的，而且每一步都真装配：身份、联系人、存储服务、账本接缝、消息服务、传输
//! 通道、发现。任何一步不可用就启动失败——节点不在「少了一半服务但看起来正常」的状态下运行。
//!
//! 每一层只认接缝：消息服务拿到的是 `LedgerPort` 与 `BlobPort`，通道拿到的是 `Channel`。
//! 因此这里也是唯一知道具体实现的地方，其他 crate 都不需要认识节点。

mod logging;
mod start;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use meshline_core::{IdentityId, MessageId, NodeId};
use meshline_crypto::{ContactOffer, PrekeyBundle, SharedSecret};
use meshline_discovery::{Discovery, DiscoveryPlan};
use meshline_internet::InternetChannel;
use meshline_message::{Conversation, DirectChat, MessageService};
use tokio::sync::{Mutex, Notify, watch};
use tokio::task::JoinHandle;

use crate::config::{NodeConfig, RoleName};
use crate::contacts::ContactBook;
use crate::error::NodeError;
use crate::history::History;
use crate::keystore::Keystore;
use crate::ledger::EmbeddedLedger;
use crate::roles::RoleConfig;
use crate::storage::StoragePlane;
use crate::wire::{InboxQueue, ObservedChannel};

pub(crate) mod channel_store;
pub(crate) mod channels;
pub mod conversations;
pub(crate) mod discovery;
pub(crate) mod events;
pub mod genesis;
pub(crate) mod group_store;
pub mod groups;
mod introspect;

/// 等对端材料的预算。端到端测试与真实启动都用它，所以它必须够短、也够长。
pub const PEER_BUDGET: Duration = Duration::from_secs(10);

/// 一个所有者侧的频道。
pub(crate) struct HeldChannel {
    /// 频道密钥与纪元。
    pub(crate) channel: meshline_crypto::Channel,
    /// 订阅者清单，发送时按它取收件身份。
    pub(crate) conversation: Conversation,
    /// 建频道时给的名字。只有所有者知道它：规格没有让频道名随分发信封走。
    pub(crate) name: String,
}

/// 装配完成、正在服务的节点。
pub struct Node {
    pub(crate) config: NodeConfig,
    pub(crate) keystore: Arc<Keystore>,
    /// 本端状态库：封盘/解盘每一份状态文件的那把设备密钥。
    pub(crate) vault: crate::vault::Vault,
    pub(crate) offer: ContactOffer,
    pub(crate) local_node: NodeId,
    pub(crate) contacts: Arc<Mutex<ContactBook>>,
    pub(crate) storage: Arc<StoragePlane>,
    pub(crate) ledger: Arc<EmbeddedLedger>,
    pub(crate) message: Mutex<MessageService>,
    pub(crate) channel: Arc<ObservedChannel<crate::transport::SharedChannel>>,
    pub(crate) inbox: Arc<InboxQueue>,
    pub(crate) chats: Mutex<BTreeMap<IdentityId, DirectChat>>,
    pub(crate) seals: Mutex<BTreeMap<IdentityId, Vec<Arc<SharedSecret>>>>,
    /// 每个对端最近一次被接受的 hello 原文：同一帧重发时不再重装会话。
    pub(crate) accepted_hello: Mutex<BTreeMap<IdentityId, Vec<u8>>>,
    /// 还没取回的附件用它到达时那条会话的封装密钥钉住，握手换代不会把它挤掉。
    pub(crate) pinned_seals: Mutex<Vec<(meshline_core::BlobId, Arc<SharedSecret>)>>,
    pub(crate) bundles: Mutex<BTreeMap<IdentityId, PrekeyBundle>>,
    pub(crate) bundle_seen: Notify,
    pub(crate) ready: Mutex<Vec<IdentityId>>,
    pub(crate) ready_seen: Notify,
    /// 落盘的消息历史：一个会话一份只追加的日志。
    pub(crate) history: History,
    /// 本端发出的消息落在哪个会话，状态推进时按它写回历史。
    pub(crate) sent: std::sync::Mutex<crate::ops::history::SentIndex>,
    /// 本端持有的群：群状态、群主签发过的记录与自己的发送链。
    pub(crate) groups: Mutex<BTreeMap<meshline_crypto::GroupId, groups::HeldGroup>>,
    /// 群状态的落盘目录。群与历史一起活过重启。
    pub(crate) groups_dir: std::path::PathBuf,
    /// 频道记录的落盘目录。记录里没有钥匙，见 [`channel_store`]。
    pub(crate) channels_dir: std::path::PathBuf,
    /// 上一次向成员要发送链的时刻（毫秒）。同一条读不了的消息会反复触发要链，这里限一下频。
    pub(crate) key_asks: std::sync::Mutex<u64>,
    /// 本端知道、但这次进程里没有钥匙的频道（重启之后的常态）。
    pub(crate) channel_records:
        Mutex<BTreeMap<meshline_crypto::ChannelId, channel_store::ChannelRecord>>,
    pub(crate) channels: Mutex<BTreeMap<meshline_crypto::ChannelId, HeldChannel>>,
    pub(crate) subscriptions:
        Mutex<BTreeMap<meshline_crypto::ChannelId, channels::SubscribedChannel>>,
    pub(crate) discovery: Discovery,
    /// 这次入网打算走哪几步（bootstrap 可能缺席，DHT 阶段永远在）。
    pub(crate) discovery_plan: DiscoveryPlan,
    /// 这次入网实际走了哪几步；没有对端不是启动失败（`C-DISC-3`）。
    pub(crate) join: meshline_discovery::JoinReport,
    pub(crate) shutdown: watch::Sender<bool>,
    /// 推给订阅者的事件流；没人订阅时每一条 send 都只是失败并被丢掉。
    pub(crate) events: tokio::sync::broadcast::Sender<events::NodeEvent>,
    serving: Mutex<Option<JoinHandle<()>>>,
}

impl Node {
    /// 按配置解锁本端状态库。
    ///
    /// 外壳先解锁、再把 [`crate::vault::Vault`] 交给 [`Node::start_with_vault`]：口令由界面问来，
    /// 节点自己不弹终端提示。身份文件缺失、密钥库不可用、状态库锁着都在这一步分出胜负。
    ///
    /// # Errors
    ///
    /// 配置里没有状态目录、身份文件不存在、没有可用的密钥库且问不到口令时返回错误。
    pub fn unlock_vault(config: &NodeConfig) -> Result<crate::vault::Vault, NodeError> {
        start::unlock::open(config)
    }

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
        self.channel.inner().channel_ref()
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
