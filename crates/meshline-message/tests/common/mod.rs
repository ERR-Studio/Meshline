// SPDX-License-Identifier: GPL-3.0-or-later
//! 测试装配：身份、设备、记录型账本与存储，以及一个可以丢包、重复、乱序的内存传输。
//!
//! 这里的东西都是替身，名字里写清楚：`Hub` 不是网络，`SharedLedger` 与 `SharedBlobs` 只是
//! 让测试能在事后读回账本与存放接缝看到了什么。

#![allow(dead_code)]

mod policy;
mod ports;
mod transport;

pub use policy::Policy;
pub use ports::{SharedBlobs, SharedLedger};
pub use transport::{Hub, Peer};

use std::collections::BTreeMap;
use std::sync::Arc;

use meshline_core::{DeviceId, IdentityId, NodeId};
use meshline_crypto::contact::ContactOffer;
use meshline_crypto::device::{DeviceAuthorization, DeviceRegistry};
use meshline_crypto::session::PeerTrust;
use meshline_crypto::{
    DeviceKeys, DevicePublicKeys, Identity, IdentityPublic, PrekeyBundle, Seed, Session,
    SessionHello,
};
use meshline_message::{Delivery, InMemoryBlobStore, InMemoryLedger, MessageService};
use meshline_transport::Channel;
use meshline_transport::ChannelError;

/// 测试里统一用的端侧时钟。
pub const NOW: u64 = 1_700_000_000_000;

/// 一个测试节点：身份、设备、服务与三条接缝。
pub struct Node {
    /// 主密钥身份，用于群管理与 Channel 发布。
    pub identity: Identity,
    /// 本节点设备的公开材料。
    pub device: DeviceKeys,
    /// 记录型账本。
    pub ledger: Arc<InMemoryLedger>,
    /// 记录型内容存放。
    pub blobs: Arc<InMemoryBlobStore>,
    /// 被测服务。
    pub service: MessageService,
    /// 本节点端点。
    pub node_id: NodeId,
    /// 本节点的通道。
    pub peer: Peer,
    /// 本身份的联系人邀请（含本设备）。
    pub contact: ContactOffer,
    /// 本身份的设备登记簿（本设备已授权）。
    pub registry: DeviceRegistry,
}

impl Node {
    /// 建立节点：种子固定，因此每次运行结果一致。
    #[must_use]
    pub fn new(persona: u8, node_byte: u8, hub: &Arc<Hub>) -> Self {
        let identity = Identity::from_seed(&Seed::from_bytes([10 + persona; Seed::LEN]));
        let device_seed = Seed::from_bytes([40 + persona; Seed::LEN]);
        let device = DeviceKeys::from_seed(&device_seed);
        let ledger = Arc::new(InMemoryLedger::new());
        let blobs = Arc::new(InMemoryBlobStore::new());
        let service = MessageService::new(
            *identity.public(),
            DeviceKeys::from_seed(&device_seed),
            Box::new(SharedLedger(Arc::clone(&ledger))),
            Box::new(SharedBlobs(Arc::clone(&blobs))),
        );
        let node_id = NodeId::from_bytes([node_byte; NodeId::LEN]);
        let peer = hub.peer(node_id);
        let mut registry = DeviceRegistry::new();
        let record = DeviceAuthorization::issue_with_nonce(
            &identity,
            device.public().descriptor(),
            "device",
            1,
            NOW,
            [7u8; 16],
        )
        .expect("label fits");
        registry
            .authorize(&record, identity.public(), NOW)
            .expect("authorize the only device");
        let contact = ContactOffer::new(
            *identity.public(),
            "node",
            vec![*device.public().descriptor()],
            [9u8; 16],
        )
        .expect("offer fits");
        Self {
            identity,
            device,
            ledger,
            blobs,
            service,
            node_id,
            peer,
            contact,
            registry,
        }
    }

    /// 身份标识。
    #[must_use]
    pub fn id(&self) -> IdentityId {
        self.identity.id()
    }

    /// 身份公钥形态。
    #[must_use]
    pub fn public(&self) -> IdentityPublic {
        *self.identity.public()
    }

    /// 本节点设备的公开材料。
    #[must_use]
    pub fn device_public(&self) -> DevicePublicKeys {
        self.device.public().clone()
    }

    /// 本节点设备的标识。
    #[must_use]
    pub fn device_id(&self) -> DeviceId {
        self.device.id()
    }

    /// 把另一个节点登记进联系人簿，连同它的设备登记簿。
    pub fn know(&mut self, other: &Node) {
        self.service.trust_device(
            other.public(),
            other.device_public(),
            other.registry.clone(),
        );
    }

    /// 寻址表里的自己那一项。
    #[must_use]
    pub fn address(&self) -> (DeviceId, NodeId) {
        (self.device_id(), self.node_id)
    }

    /// 把一条待发送的报文交给通道。
    ///
    /// # Errors
    ///
    /// 通道拒绝时返回错误。
    pub async fn hand(&self, delivery: &Delivery) -> Result<(), ChannelError> {
        self.peer
            .send(&delivery.to_node(), delivery.bytes().as_bytes())
            .await
            .map(|_| ())
    }
}

/// 两张寻址表：设备 → 端点。
#[must_use]
pub fn addresses(nodes: &[&Node]) -> BTreeMap<DeviceId, NodeId> {
    nodes.iter().map(|node| node.address()).collect()
}

/// 建立一对设备之间的会话，并把两侧需要的材料装好。
///
/// 接收方拿到会话本体（直聊正文解密）与封装密钥；发起方拿到封装密钥（用于开封回来的报文），
/// 会话本体返回给调用方，交给直聊发送句柄。
#[must_use]
pub fn establish(initiator: &mut Node, responder: &mut Node) -> Session {
    initiator.know(responder);
    responder.know(initiator);
    let bundle = PrekeyBundle::issue(responder.identity.public(), &responder.device, NOW)
        .expect("prekey bundle");
    let responder_trust = PeerTrust::new(&responder.contact, &responder.registry, NOW);
    let (initiator_session, hello) = SessionHello::initiate(
        initiator.identity.public(),
        &initiator.device,
        &bundle,
        &responder_trust,
        NOW,
    )
    .expect("initiate");
    let initiator_trust = PeerTrust::new(&initiator.contact, &initiator.registry, NOW);
    let responder_session = hello
        .accept(
            responder.identity.public(),
            &responder.device,
            &initiator_trust,
        )
        .expect("accept");
    responder
        .service
        .install_session(&initiator.device_public(), responder_session);
    initiator
        .service
        .install_seal_secret(responder.device_id(), initiator_session.sealing_secret());
    initiator_session
}
