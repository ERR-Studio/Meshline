// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

fn message(body: &[u8]) -> Record {
    Record::Message {
        seq: 7,
        id: MessageId::from_bytes([3; 32]),
        direction: Direction::Inbound,
        sender: IdentityId::from_bytes([5; 32]),
        sent_at_ms: 1_796_106_945_000,
        state: MessageState::Delivered,
        body: body.to_vec(),
    }
}

#[test]
fn every_record_kind_round_trips() {
    for record in [
        message(b"hello"),
        message(b""),
        Record::Hide {
            seq: 8,
            id: MessageId::from_bytes([3; 32]),
        },
        Record::State {
            seq: 9,
            id: MessageId::from_bytes([3; 32]),
            state: MessageState::OnChainPendingDelivery,
        },
    ] {
        let bytes = record.encode().expect("encodes");
        let (decoded, used) = Record::decode(&bytes).expect("decodes");
        assert_eq!(decoded, record);
        assert_eq!(used, bytes.len());
    }
}

#[test]
fn truncated_and_unknown_bytes_are_refused() {
    let bytes = message(b"hello").encode().expect("encodes");
    for cut in 0..bytes.len() {
        assert!(Record::decode(&bytes[..cut]).is_err(), "cut at {cut}");
    }
    let mut wrong_version = bytes.clone();
    wrong_version[0] = 9;
    assert!(Record::decode(&wrong_version).is_err());
    let mut wrong_kind = bytes;
    wrong_kind[1] = 9;
    assert!(Record::decode(&wrong_kind).is_err());
}

mod props {
    //! 记录是盘上的格式：任何一条能编出来的记录都必须原样读回，任何一段字节都不能让解码器 panic。

    use proptest::prelude::*;

    use super::*;

    fn state() -> impl Strategy<Value = MessageState> {
        prop_oneof![
            Just(MessageState::LocalPendingChain),
            Just(MessageState::OnChainPendingDelivery),
            Just(MessageState::Delivered),
        ]
    }

    fn direction() -> impl Strategy<Value = Direction> {
        prop_oneof![Just(Direction::Outbound), Just(Direction::Inbound)]
    }

    prop_compose! {
        fn record()(
            seq in any::<u64>(),
            id in any::<[u8; 32]>(),
            sender in any::<[u8; 32]>(),
            sent_at_ms in any::<u64>(),
            state in state(),
            direction in direction(),
            body in proptest::collection::vec(any::<u8>(), 0..512),
        ) -> Record {
            Record::Message {
                seq,
                id: MessageId::from_bytes(id),
                direction,
                sender: IdentityId::from_bytes(sender),
                sent_at_ms,
                state,
                body,
            }
        }
    }

    proptest! {
        #[test]
        fn any_record_round_trips_through_its_own_bytes(record in record()) {
            let bytes = record.encode().expect("encodes");
            let (decoded, used) = Record::decode(&bytes).expect("decodes");
            prop_assert_eq!(&decoded, &record);
            prop_assert_eq!(used, bytes.len());
        }

        #[test]
        fn any_hide_or_state_record_round_trips(
            seq in any::<u64>(),
            id in any::<[u8; 32]>(),
            state in state(),
            hide in any::<bool>(),
        ) {
            let id = MessageId::from_bytes(id);
            let record = if hide { Record::Hide { seq, id } } else { Record::State { seq, id, state } };
            let bytes = record.encode().expect("encodes");
            let (decoded, used) = Record::decode(&bytes).expect("decodes");
            prop_assert_eq!(&decoded, &record);
            prop_assert_eq!(used, bytes.len());
        }

        #[test]
        fn arbitrary_bytes_never_panic_the_decoder(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
            // 解不出来就是 Err；能解出来的话，用掉的长度不超过给它的字节。
            if let Ok((_, used)) = Record::decode(&bytes) {
                prop_assert!(used <= bytes.len());
            }
        }
    }
}
