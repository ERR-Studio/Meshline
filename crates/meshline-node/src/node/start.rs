// SPDX-License-Identifier: GPL-3.0-or-later
//! 启动顺序与启动日志。
//!
//! 顺序是有意的：状态库与身份先于一切，服务先于通道（消息服务必须有地方记账与存放），通道先于
//! 发现（发现拿到的是可以拨号的 peer）。每一步不可用都直接返回错误，不留下半个节点。

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use meshline_crypto::ContactOffer;
use meshline_internet::InternetChannel;
use meshline_message::MessageService;
use tokio::sync::{Mutex, Notify, watch};

use crate::config::NodeConfig;
use crate::contacts::ContactBook;
use crate::error::NodeError;
use crate::keystore::Keystore;
use crate::ledger::EmbeddedLedger;
use crate::node::{Node, discovery, now_ms, random_nonce};
use crate::storage::StoragePlane;
use crate::transport;
use crate::vault::Vault;
use crate::wire::{InboxQueue, ObservedChannel};

mod state;
pub(super) mod unlock;

impl Node {
    /// 按配置文件启动一个节点。
    ///
    /// # Errors
    ///
    /// 配置不合法、密钥缺失或权限过宽、状态库锁着、启用了尚未接线的能力、通道起不来时返回错误。
    pub async fn start(config_path: &Path) -> Result<Arc<Self>, NodeError> {
        let config = NodeConfig::load(config_path)?;
        let vault = unlock::open(&config)?;
        Self::start_inner(config, vault, None).await
    }

    /// 按配置文件启动，并注入一个内容存放面（只给端到端测试：两个节点共享一个面才扮得成一个集群）。
    ///
    /// # Errors
    ///
    /// 同 [`Node::start`]。
    pub async fn start_with_plane(
        config_path: &Path,
        plane: Option<Arc<StoragePlane>>,
    ) -> Result<Arc<Self>, NodeError> {
        let config = NodeConfig::load(config_path)?;
        let vault = unlock::open(&config)?;
        Self::start_inner(config, vault, plane).await
    }

    /// 按配置文件启动，并指定已经解锁的本端状态库。
    ///
    /// 外壳走这条：口令由界面问来，节点自己不弹终端提示。测试也用它给出的一把钥匙。
    ///
    /// # Errors
    ///
    /// 同 [`Node::start`]。
    pub async fn start_with_vault(
        config_path: &Path,
        vault: Vault,
        plane: Option<Arc<StoragePlane>>,
    ) -> Result<Arc<Self>, NodeError> {
        let config = NodeConfig::load(config_path)?;
        Self::start_inner(config, vault, plane).await
    }

    async fn start_inner(
        config: NodeConfig,
        vault: Vault,
        plane: Option<Arc<StoragePlane>>,
    ) -> Result<Arc<Self>, NodeError> {
        let key_path = config
            .node
            .key_path()
            .ok_or_else(|| NodeError::unsupported("the keystore path", "node.identity_key_path"))?;
        // 1. 迁移：升级之前留下的明文状态逐份封盘。失败即停，出错的那份保持原样。
        unlock::seal_legacy(&vault, &config, &key_path)?;

        // 2. 身份：主密钥、设备子密钥、本设备的授权记录。
        let keystore = Keystore::open(&vault, &key_path)?;
        let local_node = transport::node_id(&keystore)?;
        let now = now_ms();
        let offer = ContactOffer::new(
            *keystore.identity().public(),
            config.profile_name.as_deref().unwrap_or("meshline-node"),
            vec![*keystore.device().public().descriptor()],
            random_nonce()?,
        )?;

        // 3. 联系人：线下交换来的身份材料，和密钥文件放在一起。
        let contacts = Arc::new(Mutex::new(ContactBook::load(
            &vault,
            config.node.contacts_path(),
            now,
        )?));

        // 3b. 历史、群与频道：三样都从盘上读回来，打不开就启动失败。
        let state = state::restore(&vault, &config)?;

        // 4. 传输通道：角色决定它监听什么、是否提供中继。排在存储前面，因为存储的远端腿就长在这条
        // 通道上：分片要经它搬去别的节点。顺序仍遵守「身份先于一切、服务先于通道」。
        let internet = transport::internet_config(&config)?;
        let started = InternetChannel::start_with_identity(
            transport::transport_keypair(&keystore)?,
            internet,
        )
        .await?;
        // 一条 swarm、一个身份：节点拿着 `Arc` 收发消息，发现层拿到的是同一个句柄。
        let swarm = Arc::new(started);
        let channel = Arc::new(ObservedChannel::new(transport::SharedChannel::new(
            Arc::clone(&swarm),
        )));
        for contact in contacts.lock().await.contacts() {
            transport::register_peer(channel.inner().swarm().as_ref(), contact).await?;
        }

        // 5. 存储服务：真分片、真搬运。落点每次写入时按联系人簿重算。
        let keystore = Arc::new(keystore);
        let storage = match plane {
            Some(plane) => plane,
            None => Arc::new(crate::storage::assembly::for_node(
                local_node,
                channel.clone(),
                Arc::clone(&contacts),
                Arc::clone(&keystore),
                &config,
            )?),
        };

        // 6. 账本接缝：链客户端未合入，内存替身顶在同一 trait 后面（见 `ledger.rs`）。
        let ledger = Arc::new(EmbeddedLedger::new());

        // 7. 消息服务：真 crypto、真存储，账本是第 6 步那一个。
        let message = MessageService::new(
            *keystore.identity().public(),
            keystore.device_copy(),
            Box::new(crate::ledger::LedgerHandle(Arc::clone(&ledger))),
            Box::new(crate::storage::StorageHandle(Arc::clone(&storage))),
        );

        // 8. 发现：整段接线收敛在 `discovery::start` 一处。
        let (discovery, discovery_plan, report) = discovery::start(&config, swarm).await?;

        let (shutdown, _) = watch::channel(false);
        let node = Arc::new(Self {
            offer,
            keystore,
            local_node,
            contacts,
            storage,
            ledger,
            message: Mutex::new(message),
            channel,
            inbox: Arc::new(InboxQueue::new(meshline_transport::ChannelKind::Internet)),
            chats: Mutex::new(BTreeMap::new()),
            seals: Mutex::new(BTreeMap::new()),
            accepted_hello: Mutex::new(BTreeMap::new()),
            pinned_seals: Mutex::new(Vec::new()),
            bundles: Mutex::new(BTreeMap::new()),
            bundle_seen: Notify::new(),
            ready: Mutex::new(Vec::new()),
            ready_seen: Notify::new(),
            vault,
            history: state.history,
            sent: std::sync::Mutex::new(crate::ops::history::SentIndex::default()),
            groups: Mutex::new(
                state
                    .groups
                    .into_iter()
                    .map(|held| (held.group.id(), held))
                    .collect(),
            ),
            groups_dir: state.groups_dir,
            channels: Mutex::new(BTreeMap::new()),
            channels_dir: state.channels_dir,
            key_asks: std::sync::Mutex::new(0),
            channel_records: Mutex::new(state.channels.into_iter().collect()),
            subscriptions: Mutex::new(BTreeMap::new()),
            discovery,
            discovery_plan,
            join: report,
            shutdown,
            events: Node::event_channel(),
            serving: Mutex::new(None),
            config,
        });

        node.announce_startup();
        // 先装成员门，再开始收消息：门是「这个会话里谁能发」的唯一依据，收件端的检查是失败即拒，
        // 所以顺序反过来的话，启动窗口里到达的群消息会被拒（不会放行，但会丢）。
        node.restore_groups().await;
        node.spawn_serve().await;
        Ok(node)
    }
}
