// SPDX-License-Identifier: GPL-3.0-or-later
//! 群管理授权矩阵：增删成员与改群名只认群主密钥，被移除的成员发不了消息。

mod common;

use common::{Hub, Node, Policy};
use meshline_message::{Group, GroupRecord, ManagementOp, MessageError};
use std::sync::Arc;

#[tokio::test]
async fn only_the_owner_key_authorizes_group_management() {
    let hub = Arc::new(Hub::new(Policy::perfect()));
    let alice = Node::new(0, 1, &hub);
    let bob = Node::new(1, 2, &hub);
    let carol = Node::new(2, 3, &hub);

    let mut group = Group::create(&alice.public(), "team", [bob.id()]);

    // 群主：三种动作都能签发并生效。
    let add = group
        .add_member(&alice.identity, carol.id(), common::NOW)
        .expect("owner adds");
    assert_eq!(add.op(), &ManagementOp::Add(carol.id()));
    group.apply(&add, &alice.public()).expect("apply add");
    assert!(group.conversation().is_member(&carol.id()));

    let rename = group
        .rename(&alice.identity, "team-v2", common::NOW)
        .expect("owner renames");
    group.apply(&rename, &alice.public()).expect("apply rename");
    assert_eq!(group.name(), "team-v2");

    let remove = group
        .remove_member(&alice.identity, carol.id(), common::NOW)
        .expect("owner removes");
    group.apply(&remove, &alice.public()).expect("apply remove");
    assert!(!group.conversation().is_member(&carol.id()));

    // 成员用自己的密钥签发：被拒绝，状态不变。
    let before = group.name().to_owned();
    for attempt in [
        group.add_member(&bob.identity, carol.id(), common::NOW),
        group.remove_member(&bob.identity, alice.id(), common::NOW),
        group.rename(&bob.identity, "hijacked", common::NOW),
    ] {
        assert!(matches!(attempt, Err(MessageError::WrongGroupOwner { .. })));
    }
    assert_eq!(group.name(), before);

    // 非成员同样不行。
    let stranger = group.add_member(&carol.identity, carol.id(), common::NOW);
    assert!(matches!(
        stranger,
        Err(MessageError::WrongGroupOwner { .. })
    ));

    // 群主不能被删掉。
    let self_remove = group
        .remove_member(&alice.identity, alice.id(), common::NOW)
        .expect("signed");
    assert!(group.apply(&self_remove, &alice.public()).is_err());
}

#[tokio::test]
async fn a_replayed_management_record_cannot_restore_a_removed_member() {
    let hub = Arc::new(Hub::new(Policy::perfect()));
    let alice = Node::new(0, 1, &hub);
    let bob = Node::new(1, 2, &hub);

    let mut group = Group::create(&alice.public(), "team", []);
    let add = group
        .add_member(&alice.identity, bob.id(), common::NOW)
        .expect("owner adds");
    group.apply(&add, &alice.public()).expect("applied add");
    assert!(group.conversation().is_member(&bob.id()));

    let removal = group
        .remove_member(&alice.identity, bob.id(), common::NOW + 1)
        .expect("owner removes");
    group
        .apply(&removal, &alice.public())
        .expect("applied removal");
    assert!(!group.conversation().is_member(&bob.id()));

    // 重放那条「加人」记录：签名与群标识都对，但版本不再接得上。
    let replay = group.apply(&add, &alice.public());
    assert!(matches!(replay, Err(MessageError::StaleGroupRecord { .. })));
    assert!(!group.conversation().is_member(&bob.id()));
}

#[tokio::test]
async fn a_record_cannot_be_replayed_into_another_group() {
    let hub = Arc::new(Hub::new(Policy::perfect()));
    let alice = Node::new(0, 1, &hub);
    let bob = Node::new(1, 2, &hub);

    let group = Group::create(&alice.public(), "team", [bob.id()]);
    let record = group
        .add_member(&alice.identity, bob.id(), common::NOW)
        .expect("signed");

    // 同一个群主、另一个群名派生出另一个群标识：记录不属于那里。
    let mut other = Group::create(&alice.public(), "another-team", []);
    assert!(other.apply(&record, &alice.public()).is_err());

    // 拿另一个身份的密钥去应用：记录属于群主，不属于调用者。
    let mut third = Group::create(&alice.public(), "team", []);
    let impostor = Group::create(&bob.public(), "team", [alice.id()]);
    assert!(
        third
            .apply(
                &impostor
                    .add_member(&bob.identity, alice.id(), common::NOW)
                    .expect("signed by the impostor owner"),
                &bob.public()
            )
            .is_err()
    );
}

#[tokio::test]
async fn a_removed_member_cannot_publish() {
    let hub = Arc::new(Hub::new(Policy::perfect()));
    let alice = Node::new(0, 1, &hub);
    let bob = Node::new(1, 2, &hub);

    let mut group = Group::create(&alice.public(), "team", [bob.id()]);
    assert!(group.conversation().publisher(bob.id()).is_ok());

    let removal = group
        .remove_member(&alice.identity, bob.id(), common::NOW)
        .expect("signed");
    group.apply(&removal, &alice.public()).expect("applied");

    let attempt = group.conversation().publisher(bob.id());
    assert!(matches!(attempt, Err(MessageError::NotPermitted { .. })));
}

#[tokio::test]
async fn a_signed_record_travels_as_bytes_and_replays_into_the_same_group() {
    let hub = Arc::new(Hub::new(Policy::perfect()));
    let alice = Node::new(0, 1, &hub);
    let bob = Node::new(1, 2, &hub);
    let carol = Node::new(2, 3, &hub);

    // 群主先建一个只有自己的群，再用签名的记录把成员加进来：成员拿到的是同一串记录，
    // 重放出来的群状态必须与群主本端逐字段相同。
    let mut group = Group::create(&alice.public(), "team", []);
    let mut records = Vec::new();
    for member in [bob.id(), carol.id()] {
        let record = group
            .add_member(&alice.identity, member, common::NOW)
            .expect("owner adds");
        group.apply(&record, &alice.public()).expect("apply add");
        records.push(record);
    }

    // 线格式：发出去的是字节，收回来的是同一条记录。
    let wire: Vec<Vec<u8>> = records.iter().map(GroupRecord::to_bytes).collect();
    let decoded: Vec<GroupRecord> = wire
        .iter()
        .map(|bytes| GroupRecord::from_bytes(bytes).expect("decodes"))
        .collect();
    assert_eq!(decoded, records);

    let replayed = Group::replay(&alice.public(), "team", &decoded).expect("replays");
    assert_eq!(replayed.id(), group.id());
    assert_eq!(replayed.name(), group.name());
    assert_eq!(replayed.revision(), group.revision());
    assert_eq!(
        replayed.conversation().members().collect::<Vec<_>>(),
        group.conversation().members().collect::<Vec<_>>()
    );

    // 被篡改的字节不会被当成记录；签名不符的记录重放不出来。
    let mut tampered = wire[1].clone();
    let last = tampered.len() - 1;
    tampered[last] ^= 0xff;
    let forged = GroupRecord::from_bytes(&tampered).expect("still parses");
    assert!(matches!(
        forged.verify(&alice.public(), group.id()),
        Err(MessageError::Crypto(_))
    ));
    assert!(Group::replay(&alice.public(), "team", &[forged]).is_err());
    for cut in 0..wire[1].len() {
        assert!(GroupRecord::from_bytes(&wire[1][..cut]).is_err());
    }
}
