// SPDX-License-Identifier: GPL-3.0-or-later
//! 帧编解码的属性测试：任意字节无损往返，说明编解码只看长度。

use super::*;
use proptest::prelude::*;

proptest! {
    /// 任何字节序列（含 UTF-8 非法、全零、含帧头字节）都能无损往返，说明编解码只看长度。
    #[test]
    fn roundtrip_is_byte_exact(payload in proptest::collection::vec(any::<u8>(), 0..4096), limit in 0usize..4096) {
        let result = encode(&payload, limit);
        let over_limit = payload.len() > limit;
        if over_limit {
            let refused = matches!(result, Err(FrameError::TooLarge { .. }));
            prop_assert!(refused);
        } else {
            let bytes = result.expect("frame fits the limit");
            let mut decoder = Decoder::new(limit);
            decoder.feed(&bytes);
            let frame = decoder.next_frame().expect("well formed").expect("one frame");
            prop_assert_eq!(frame, payload);
            prop_assert!(decoder.next_frame().expect("well formed").is_none());
        }
    }

    /// 分片与重组对任意长度、任意 MTU 都无损。
    #[test]
    fn fragmentation_roundtrips(message in proptest::collection::vec(any::<u8>(), 0..2048), mtu in 1usize..256) {
        let frames = fragment(&message, mtu).expect("non-zero mtu");
        prop_assert!(frames.iter().all(|frame| frame.len() <= mtu));
        prop_assert_eq!(reassemble(&frames), message);
    }
}

#[test]
fn decoder_refuses_a_length_that_would_overrun_the_limit() {
    let mut decoder = Decoder::new(16);
    decoder.feed(&[0xff, 0xff, 0xff, 0xff]);
    assert_eq!(
        decoder.next_frame(),
        Err(FrameError::LengthOutOfRange {
            declared: u32::MAX as usize,
            limit: 16
        })
    );
}

#[test]
fn decoder_holds_a_partial_frame_until_it_completes() {
    let mut decoder = Decoder::new(8);
    decoder.feed(&[0, 0, 0, 3, b'a']);
    assert_eq!(decoder.next_frame().expect("no error"), None);
    decoder.feed(b"bc");
    assert_eq!(
        decoder.next_frame().expect("no error"),
        Some(b"abc".to_vec())
    );
    assert_eq!(decoder.buffered(), 0);
}

#[test]
fn an_empty_message_yields_no_frames() {
    assert!(fragment(b"", 4).expect("non-zero mtu").is_empty());
}
