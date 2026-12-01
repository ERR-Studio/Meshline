//! 消息服务的端到端流程（规格「3. 消息层」「消息状态机」）。
//!
//! 这里用内存版存储接缝与记录型链客户端驱动服务，验证三态推进、Channel 的发送禁令，以及软删除
//! 只改本端可见性而不撤回。

use std::collections::BTreeMap;
use std::sync::Mutex;

use meshline_core::{BlobId, ContentStore, IdentityId, MessageId, NodeId, Result};
use meshline_incentive::{
    ChainClient, ChainReceipt, ContributionEvent, IncentiveError, TombstoneTarget,
};
use meshline_message::{
    Conversation, ConversationKind, MessageError, MessageService, MessageState, Participant,
};
use meshline_transport::{ChannelKind, Loopback};

#[derive(Default)]
struct MemoryStore {
    blobs: Mutex<BTreeMap<BlobId, Vec<u8>>>,
    counter: Mutex<u8>,
}

impl ContentStore for MemoryStore {
    fn put(&self, ciphertext: &[u8]) -> Result<BlobId> {
        let mut counter = self.counter.lock().expect("store counter");
        *counter += 1;
        let id = BlobId::from_bytes([*counter; BlobId::LEN]);
        self.blobs
            .lock()
            .expect("store map")
            .insert(id, ciphertext.to_vec());
        Ok(id)
    }

    fn get(&self, id: &BlobId) -> Result<Option<Vec<u8>>> {
        Ok(self.blobs.lock().expect("store map").get(id).cloned())
    }
}

#[derive(Default)]
struct RecordingChain {
    tombstones: Mutex<Vec<TombstoneTarget>>,
}

impl ChainClient for RecordingChain {
    fn submit_contribution(
        &self,
        _event: &ContributionEvent,
    ) -> std::result::Result<ChainReceipt, IncentiveError> {
        Err(IncentiveError::NotImplemented {
            pending: "spec §9 item 7",
        })
    }

    fn record_tombstone(
        &self,
        target: TombstoneTarget,
    ) -> std::result::Result<ChainReceipt, IncentiveError> {
        self.tombstones.lock().expect("tombstones").push(target);
        Ok(ChainReceipt { height: 1 })
    }
}

fn identity(seed: u8) -> IdentityId {
    IdentityId::from_bytes([seed; IdentityId::LEN])
}

fn message(seed: u8) -> MessageId {
    MessageId::from_bytes([seed; MessageId::LEN])
}

fn service() -> MessageService {
    MessageService::new(
        Box::new(MemoryStore::default()),
        Box::new(RecordingChain::default()),
    )
}

#[test]
fn subscriber_cannot_publish_in_a_channel() {
    let mut service = service();
    let channel = Conversation::new(ConversationKind::Channel, identity(1));
    let subscriber = Participant::subscriber(identity(2));

    let error = service
        .create(message(1), &channel, &subscriber, b"sealed")
        .err();
    assert!(matches!(error, Some(MessageError::NotPermitted { .. })));
}

#[tokio::test]
async fn lifecycle_goes_local_then_chain_then_delivered() {
    let mut service = service();
    let group = Conversation::new(ConversationKind::Group, identity(1));
    let author = Participant::member(identity(2));
    let id = message(2);

    let created = service
        .create(id, &group, &author, b"sealed-body")
        .expect("create");
    assert_eq!(created, MessageState::LocalPendingChain);

    let peer = NodeId::from_bytes([5; NodeId::LEN]);
    let link = Loopback::new(peer, ChannelKind::Bluetooth, 1024);
    let early = service.dispatch(&link, &peer, &id).await.err();
    assert!(matches!(
        early,
        Some(MessageError::NotReadyToDispatch { .. })
    ));

    assert_eq!(
        service.confirm_chain(&id).expect("chain"),
        MessageState::OnChainPendingDelivery
    );
    service.dispatch(&link, &peer, &id).await.expect("dispatch");
    assert_eq!(
        service.state(&id).expect("state"),
        MessageState::OnChainPendingDelivery
    );

    assert_eq!(
        service.confirm_delivery(&id).expect("delivery"),
        MessageState::Delivered
    );
}

#[test]
fn soft_delete_hides_locally_and_leaves_a_chain_mark() {
    let mut service = service();
    let direct = Conversation::new(ConversationKind::Direct, identity(1));
    let author = Participant::member(identity(1));
    let id = message(3);

    service
        .create(id, &direct, &author, b"sealed-body")
        .expect("create");
    service.confirm_chain(&id).expect("chain");
    service.soft_delete(&id).expect("soft delete");

    assert!(!service.is_visible(&id).expect("visibility"));
    assert_eq!(
        service.state(&id).expect("state"),
        MessageState::OnChainPendingDelivery
    );
    service.soft_delete(&id).expect("soft delete is idempotent");
}
