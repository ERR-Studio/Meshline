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
