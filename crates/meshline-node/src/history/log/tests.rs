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

fn key() -> crate::vault::StateKey {
    crate::vault::StateKey::generate().expect("a random key")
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
    let key = key();
    append(&key, &path, &record(1, b"first")).expect("append");
    append(&key, &path, &record(2, b"second")).expect("append");
    // 模拟崩溃：尾部多出半条记录。
    let mut handle = OpenOptions::new().append(true).open(&path).expect("open");
    handle.write_all(&[0, 0, 0, 9, b'x']).expect("torn tail");
    drop(handle);

    let (records, torn) = load(&key, &path).expect("load");
    assert_eq!(records.len(), 2);
    assert_eq!(torn, 5);
    // 尾巴已经被截掉：再读一次是干净的。
    let (again, torn) = load(&key, &path).expect("reload");
    assert_eq!(again.len(), 2);
    assert_eq!(torn, 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rewriting_publishes_the_new_set_atomically() {
    let dir = temp("rewrite");
    let path = dir.join("log");
    let key = key();
    append(&key, &path, &record(1, b"a")).expect("append");
    append(&key, &path, &record(2, b"b")).expect("append");
    rewrite(&key, &path, &[record(2, b"b")]).expect("rewrite");
    let (records, torn) = load(&key, &path).expect("load");
    assert_eq!(records, vec![record(2, b"b")]);
    assert_eq!(torn, 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_plaintext_log_is_sealed_by_the_migration_and_reads_back_unchanged() {
    let dir = temp("migrate");
    let path = dir.join("direct-11.log");
    let key = key();
    // 旧版本留下的明文：两条 [u32 长度][记录] 帧。
    let mut plain = Vec::new();
    for record in [record(1, b"one"), record(2, b"two")] {
        let payload = record.encode().expect("encode");
        plain.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        plain.extend_from_slice(&payload);
    }
    std::fs::write(&path, &plain).expect("write a plaintext log");
    assert!(!crate::vault::is_sealed_bytes(
        &std::fs::read(&path).expect("read")
    ));
    // 不迁移就读不了：报错点名要跑迁移，而不是把明文当成「空历史」。
    assert!(load(&key, &path).is_err());

    assert!(migrate(&key, &path).expect("migrate"));
    assert!(crate::vault::is_sealed_bytes(
        &std::fs::read(&path).expect("read")
    ));
    let (records, torn) = load(&key, &path).expect("load");
    assert_eq!(records, vec![record(1, b"one"), record(2, b"two")]);
    assert_eq!(torn, 0);
    // 幂等：第二次什么都不做。
    assert!(!migrate(&key, &path).expect("migrate again"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_state_plan_leaves_history_logs_to_this_modules_migration() {
    // 升级的真实顺序：状态库的整份迁移先跑，历史日志随后由它自己的记录级迁移接住。
    let dir = temp("plan");
    let key = key();
    let root = dir.join("history");
    std::fs::create_dir_all(&root).expect("history dir");
    let path = root.join("direct-11.log");
    let mut plain = Vec::new();
    for record in [record(1, b"one"), record(2, b"two")] {
        let payload = record.encode().expect("encode");
        plain.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        plain.extend_from_slice(&payload);
    }
    std::fs::write(&path, &plain).expect("write a plaintext log");
    let plan = crate::vault::Plan {
        keystore: dir.join("identity.key"),
        contacts: None,
        data_dir: dir.clone(),
    };
    crate::vault::migrate(&key, &plan).expect("the state plan");
    assert!(
        !crate::vault::is_sealed_bytes(&std::fs::read(&path).expect("read")),
        "the whole-file migration must not touch a log: its layout is per record"
    );

    assert!(migrate(&key, &path).expect("the record migration"));
    let (records, torn) = load(&key, &path).expect("the log reads back after both migrations");
    assert_eq!(records, vec![record(1, b"one"), record(2, b"two")]);
    assert_eq!(torn, 0);
    let _ = std::fs::remove_dir_all(&dir);
}
