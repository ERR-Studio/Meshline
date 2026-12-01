// SPDX-License-Identifier: GPL-3.0-or-later
use meshline_core::{IdentityId, MessageId};
use meshline_message::MessageState;

use super::*;
use crate::history::Direction;

fn draft(id: MessageId, body: &[u8]) -> Draft {
    Draft {
        id,
        direction: Direction::Inbound,
        sender: IdentityId::from_bytes([2; 32]),
        sent_at_ms: 7,
        state: MessageState::Delivered,
        body: body.to_vec(),
    }
}

fn history(name: &str) -> (History, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("meshline-history-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let vault = crate::vault::Vault::with_key(
        dir.clone(),
        crate::vault::StateKey::generate().expect("a random key"),
    );
    (
        History::open(vault, dir.clone()).expect("history opens"),
        dir,
    )
}

#[test]
fn appending_the_same_message_twice_records_it_once() {
    // 重发是常态：收件端幂等，历史也必须幂等，否则重试路径会把一句话记成两条。
    let (history, dir) = history("idempotent");
    let peer = ConversationRef::Direct(IdentityId::from_bytes([3; 32]));
    let id = MessageId::from_bytes([4; 32]);
    let first = history.append(peer, draft(id, b"once")).expect("append");
    let again = history
        .append(peer, draft(id, b"once"))
        .expect("append again");
    assert_eq!(first, again, "同一个编号拿到同一个游标");
    let page = history.page(peer, None, 10).expect("page");
    assert_eq!(page.entries.len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn hiding_and_state_advances_ignore_messages_this_log_never_saw() {
    let (history, dir) = history("unknown");
    let peer = ConversationRef::Direct(IdentityId::from_bytes([3; 32]));
    let id = MessageId::from_bytes([5; 32]);
    assert!(
        !history.hide(peer, id).expect("hide is a no-op"),
        "一条没见过的消息不产出隐藏记录"
    );
    history
        .record_state(peer, id, MessageState::Delivered)
        .expect("a state advance for an unknown message is a no-op");
    let page = history.page(peer, None, 10).expect("page");
    assert!(page.entries.is_empty());

    history.append(peer, draft(id, b"known")).expect("append");
    assert!(history.hide(peer, id).expect("hide"));
    assert!(!history.hide(peer, id).expect("already hidden"));
    assert!(
        history.find(peer, id).expect("find").is_none(),
        "隐藏之后查不到"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
