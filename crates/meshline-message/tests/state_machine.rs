// SPDX-License-Identifier: GPL-3.0-or-later
//! 三态状态机：只有三个状态、只有两个外部事件、没有任何已读出口。

mod common;

use common::{Hub, Node, Policy, addresses, establish};
use meshline_core::MessageId;
use meshline_message::{
    Conversation, DirectChat, InMemoryBlobStore, LedgerAnchor, LedgerError, LedgerPort,
    LedgerRecord, MessageError, MessageService, MessageState, TombstoneRecord,
};
use std::sync::Arc;

fn message(seed: u8) -> MessageId {
    MessageId::from_bytes([seed; MessageId::LEN])
}

/// 永远拒绝的账本：证明「上链失败」不会让状态往前走。
struct RefusingLedger;

impl LedgerPort for RefusingLedger {
    fn commit(&self, _record: &LedgerRecord) -> Result<LedgerAnchor, LedgerError> {
        Err(LedgerError::Rejected {
            reason: "chain is not synced",
        })
    }

    fn tombstone(&self, _record: &TombstoneRecord) -> Result<LedgerAnchor, LedgerError> {
        Err(LedgerError::Rejected {
            reason: "chain is not synced",
        })
    }
}

#[test]
fn there_are_exactly_three_states_and_none_of_them_is_read() {
    // 穷尽匹配、没有通配分支：多加一个状态会让这个测试编译失败。
    let labels: Vec<&str> = MessageState::ALL
        .iter()
        .map(|state| match state {
            MessageState::LocalPendingChain => "local-pending-chain",
            MessageState::OnChainPendingDelivery => "on-chain-pending-delivery",
            MessageState::Delivered => "delivered",
        })
        .collect();
    assert_eq!(labels.len(), 3);
    assert!(!labels.iter().any(|label| label.contains("read")));
    assert_eq!(
        MessageState::ALL
            .iter()
            .filter(|state| state.is_terminal())
            .count(),
        1
    );
}

#[tokio::test]
async fn the_state_walks_two_steps_and_never_skips_one() {
    let hub = Arc::new(Hub::new(Policy::perfect()));
    let mut alice = Node::new(0, 1, &hub);
    let mut bob = Node::new(1, 2, &hub);
    alice.know(&bob);

    let conversation = Conversation::direct(alice.id(), bob.id());
    let mine = establish(&mut alice, &mut bob);
    let publisher = conversation
        .publisher(alice.id())
        .expect("member publishes");
    let mut chat =
        DirectChat::new(conversation, publisher, bob.id(), bob.device_id(), mine).expect("chat");

    let id = message(1);
    let state = alice
        .service
        .send(&mut chat, id, b"hello", None, common::NOW)
        .expect("send");
    assert_eq!(state, MessageState::LocalPendingChain);
    assert_eq!(alice.service.state(&id).expect("state"), state);

    // 没上链就不能发：跳步被拒绝，状态不变。
    let early = alice
        .service
        .dispatch(&id, &alice.peer, &addresses(&[&alice, &bob]))
        .await
        .err();
    assert!(matches!(
        early,
        Some(MessageError::NotReadyToDispatch { .. })
    ));
    assert_eq!(
        alice.service.state(&id).expect("state"),
        MessageState::LocalPendingChain
    );

    // 账本提交：进入第二态。
    assert_eq!(
        alice.service.commit(&id).expect("commit"),
        MessageState::OnChainPendingDelivery
    );
    // 再提交一次是非法推进，而且不会真的再写一条账本记录。
    assert!(matches!(
        alice.service.commit(&id).err(),
        Some(MessageError::InvalidTransition { .. })
    ));
    assert_eq!(alice.ledger.commits().len(), 1);
    assert_eq!(
        alice.service.state(&id).expect("state"),
        MessageState::OnChainPendingDelivery
    );
}

#[tokio::test]
async fn a_rejected_ledger_commit_leaves_the_message_local() {
    let hub = Arc::new(Hub::new(Policy::perfect()));
    let mut alice = Node::new(0, 1, &hub);
    let mut bob = Node::new(1, 2, &hub);

    let mut service = MessageService::new(
        alice.public(),
        meshline_crypto::DeviceKeys::from_seed(&meshline_crypto::Seed::from_bytes([40; 32])),
        Box::new(RefusingLedger),
        Box::new(InMemoryBlobStore::new()),
    );
    service.trust_device(bob.public(), bob.device_public(), bob.registry.clone());

    let conversation = Conversation::direct(alice.id(), bob.id());
    let mine = establish(&mut alice, &mut bob);
    service.install_seal_secret(bob.device_id(), mine.sealing_secret());
    let publisher = conversation.publisher(alice.id()).expect("publisher");
    let mut chat =
        DirectChat::new(conversation, publisher, bob.id(), bob.device_id(), mine).expect("chat");
    let id = message(2);
    service
        .send(&mut chat, id, b"pending", None, common::NOW)
        .expect("send");

    let error = service.commit(&id).err();
    assert!(matches!(error, Some(MessageError::Ledger(_))));
    assert_eq!(
        service.state(&id).expect("state"),
        MessageState::LocalPendingChain
    );
}

#[test]
fn a_message_cannot_be_created_twice() {
    let hub = Arc::new(Hub::new(Policy::perfect()));
    let mut alice = Node::new(0, 1, &hub);
    let mut bob = Node::new(1, 2, &hub);
    alice.know(&bob);

    let conversation = Conversation::direct(alice.id(), bob.id());
    let mine = establish(&mut alice, &mut bob);
    let publisher = conversation.publisher(alice.id()).expect("publisher");
    let mut chat =
        DirectChat::new(conversation, publisher, bob.id(), bob.device_id(), mine).expect("chat");

    let id = message(3);
    alice
        .service
        .send(&mut chat, id, b"one", None, common::NOW)
        .expect("first");
    let error = alice
        .service
        .send(&mut chat, id, b"two", None, common::NOW)
        .err();
    assert!(matches!(
        error,
        Some(MessageError::DuplicateMessageId { .. })
    ));
}
