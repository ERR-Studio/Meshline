// SPDX-License-Identifier: GPL-3.0-or-later
//! 线格式的自检：往返、截断与未知用途。

use super::NodeFrame;

#[test]
fn every_frame_kind_round_trips() {
    let frames = [
        NodeFrame::PrekeyRequest,
        NodeFrame::Prekey(vec![1, 2, 3]),
        NodeFrame::Hello(vec![4]),
        NodeFrame::Grant(vec![5, 6]),
        NodeFrame::Message(vec![7; 40]),
        NodeFrame::SessionReady,
    ];
    for frame in frames {
        assert_eq!(
            NodeFrame::decode(&frame.encode()).expect("round trip"),
            frame
        );
    }
}

#[test]
fn an_empty_or_unknown_payload_is_refused() {
    assert!(NodeFrame::decode(&[]).is_err());
    assert!(NodeFrame::decode(&[99, 1, 2]).is_err());
}

use proptest::prelude::*;

fn body() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..2048)
}

fn frame() -> impl Strategy<Value = NodeFrame> {
    prop_oneof![
        Just(NodeFrame::PrekeyRequest),
        Just(NodeFrame::SessionReady),
        body().prop_map(NodeFrame::Prekey),
        body().prop_map(NodeFrame::Hello),
        body().prop_map(NodeFrame::Grant),
        body().prop_map(NodeFrame::Message),
        body().prop_map(NodeFrame::GroupLog),
        body().prop_map(NodeFrame::GroupKey),
        body().prop_map(NodeFrame::Subscribe),
        body().prop_map(NodeFrame::GroupKeyRequest),
    ]
}

proptest! {
    /// 编码再解码必须还原成同一帧，且载荷逐字节不变。
    #[test]
    fn round_trip_is_lossless(frame in frame()) {
        let encoded = frame.encode();
        prop_assert_eq!(encoded.len(), 1 + frame.body_len());
        prop_assert_eq!(NodeFrame::decode(&encoded).expect("round trip"), frame);
    }

    /// 任意截断都必须报错或解出原帧，绝不把半截字节当成一帧接受。
    #[test]
    fn truncation_never_decodes_to_a_different_frame(frame in frame(), cut in 0usize..=2048) {
        let encoded = frame.encode();
        let cut = cut.min(encoded.len().saturating_sub(1));
        let truncated = &encoded[..cut];
        if let Ok(decoded) = NodeFrame::decode(truncated) {
            prop_assert_eq!(decoded.encode(), truncated.to_vec());
        }
    }

    /// 未知用途标识一律拒绝，不猜用途。
    #[test]
    fn unknown_kinds_are_refused(kind in 12u8..=254, body in body()) {
        let mut bytes = vec![kind];
        bytes.extend_from_slice(&body);
        prop_assert!(NodeFrame::decode(&bytes).is_err());
    }
}
