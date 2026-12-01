//! 启动顺序与启动日志。
//!
//! 顺序是有意的：身份先于一切，服务先于通道（消息服务必须有地方记账与存放），通道先于发现
//! （发现拿到的是可以拨号的 peer）。每一步不可用都直接返回错误，不留下半个节点。

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use meshline_crypto::ContactOffer;
use meshline_internet::InternetChannel;
use meshline_message::MessageService;
use tokio::sync::{Mutex, Notify, watch};

use crate::config::{LogLevel, NodeConfig};
use crate::contacts::ContactBook;
use crate::error::NodeError;
use crate::keystore::Keystore;
use crate::ledger::EmbeddedLedger;
use crate::node::{Node, discovery, now_ms, random_nonce};
use crate::storage::StoragePlane;
use crate::transport;
use crate::wire::{InboxQueue, ObservedChannel};

impl Node {
    /// 按配置文件启动一个节点。
    ///
    /// # Errors
    ///
    /// 配置不合法、密钥缺失或权限过宽、启用了尚未接线的能力、通道起不来时返回错误。
    pub async fn start(config_path: &Path) -> Result<Arc<Self>, NodeError> {
        Self::start_with_plane(config_path, None).await
    }

    /// 按配置文件启动，并可以注入一个内容存放面。
    ///
    /// 注入点只给端到端测试用：两个节点共享同一个存储面，才能在一个进程里扮演「一个集群」。
    /// 生产路径走 [`Node::start`]，那里由节点自己建存储面。
    ///
    /// # Errors
    ///
    /// 同 [`Node::start`]。
    pub async fn start_with_plane(
        config_path: &Path,
        plane: Option<Arc<StoragePlane>>,
    ) -> Result<Arc<Self>, NodeError> {
        // 1. 配置：角色的唯一来源。
        let config = NodeConfig::load(config_path)?;
        if config.node.keystore == crate::config::Keystore::Os {
            return Err(NodeError::unsupported(
                "the OS keystore",
                "no platform keystore binding exists yet; use keystore = \"file\"",
            ));
        }

        // 2. 身份：主密钥、设备子密钥、本设备的授权记录。
        let key_path = config
            .node
            .key_path()
            .ok_or_else(|| NodeError::unsupported("the keystore path", "node.identity_key_path"))?;
        let keystore = Keystore::open(&key_path)?;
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
            config.node.contacts_path(),
            now,
        )?));

        // 4. 传输通道：角色决定它监听什么、是否提供中继。
        //
        // 排在存储前面，因为存储的远端腿就长在这条通道上：分片要经它搬去别的节点。顺序仍然
        // 遵守「身份先于一切、服务先于通道」——通道不依赖任何服务，存储的下半截依赖通道。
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
        let policy = config.erasure_policy_for_profile()?;
        let storage = match plane {
            Some(plane) => plane,
            None => Arc::new(crate::storage::assembly::for_node(
                local_node,
                channel.clone(),
                Arc::clone(&contacts),
                Arc::clone(&keystore),
                policy,
                crate::storage::quota_for(config.storage.capacity_gib),
                config.storage.enabled,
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
            channels: Mutex::new(BTreeMap::new()),
            subscriptions: Mutex::new(Vec::new()),
            discovery,
            discovery_plan,
            join: report,
            shutdown,
            events: Node::event_channel(),
            serving: Mutex::new(None),
            config,
        });

        node.announce_startup();
        node.spawn_serve().await;
        Ok(node)
    }

    async fn spawn_serve(self: &Arc<Self>) {
        // 先订阅再启动：否则一次「刚起来就关停」会让循环错过那个信号。
        let shutdown = self.shutdown.subscribe();
        let node = Arc::clone(self);
        let handle = tokio::spawn(async move { crate::serve::run(node, shutdown).await });
        *self.serving.lock().await = Some(handle);
    }

    fn announce_startup(&self) {
        let roles = self
            .role_names()
            .iter()
            .map(|role| format!("{role:?}").to_lowercase())
            .collect::<Vec<_>>()
            .join(", ");
        self.log(
            LogLevel::Info,
            &format!(
                "{} active: roles [{roles}], node {}",
                self.config
                    .profile_name
                    .as_deref()
                    .unwrap_or("meshline-node"),
                self.local_node
            ),
        );
        self.log(
            LogLevel::Info,
            &discovery::announcement(&self.discovery_plan, &self.join),
        );
    }

    pub(crate) fn log(&self, level: LogLevel, message: &str) {
        if level <= self.config.node.log_level {
            eprintln!("meshline node {}: {message}", self.local_node);
        }
    }
}
