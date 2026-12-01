// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use meshline_core::{IdentityId, MessageId};
use meshline_message::MessageState;

fn record(seq: u64, body: &[u8]) -> Record {
    Record::Message {
        seq,
        id: MessageId::from_bytes([1; 32]),
        direction: super::super::record::Direction::Outbound,
        sender: IdentityId::from_bytes([2; 32]),
        sent_at_ms: 5,
        state: MessageState::LocalPendingChain,
        body: body.to_vec(),
    }
}

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("meshline-history-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

#[test]
fn appended_records_survive_reopening_and_a_torn_tail_is_dropped() {
    let dir = temp("torn");
    let path = dir.join("log");
    append(&path, &record(1, b"first")).expect("append");
    append(&path, &record(2, b"second")).expect("append");
    // 模拟崩溃：尾部多出半条记录。
    let mut handle = OpenOptions::new().append(true).open(&path).expect("open");
    handle.write_all(&[0, 0, 0, 9, b'x']).expect("torn tail");
    drop(handle);

    let (records, torn) = load(&path).expect("load");
    assert_eq!(records.len(), 2);
    assert_eq!(torn, 5);
    // 尾巴已经被截掉：再读一次是干净的。
    let (again, torn) = load(&path).expect("reload");
    assert_eq!(again.len(), 2);
    assert_eq!(torn, 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rewriting_publishes_the_new_set_atomically() {
    let dir = temp("rewrite");
    let path = dir.join("log");
    append(&path, &record(1, b"a")).expect("append");
    append(&path, &record(2, b"b")).expect("append");
    rewrite(&path, &[record(2, b"b")]).expect("rewrite");
    let (records, torn) = load(&path).expect("load");
    assert_eq!(records, vec![record(2, b"b")]);
    assert_eq!(torn, 0);
    let _ = std::fs::remove_dir_all(&dir);
}
