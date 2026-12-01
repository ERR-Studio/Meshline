// SPDX-License-Identifier: GPL-3.0-or-later
//! 线协议的属性测试：任何字节都不许把解码器弄崩，构造出来的帧必须原样回环。

use super::{NONCE_LEN, ShardFrame, ShardProof};
use crate::{shard::ShardDigest, store::ShardKey};
use meshline_core::{BlobId, DeviceId};
use proptest::prelude::*;

fn key(index: u16) -> ShardKey {
    ShardKey::new(BlobId::from_bytes([0x2a; BlobId::LEN]), 7, 3, index)
}

fn nonce(seed: u8) -> [u8; NONCE_LEN] {
    [seed; NONCE_LEN]
}

fn proof(seed: u8) -> ShardProof {
    ShardProof {
        device: DeviceId::from_bytes([seed; DeviceId::LEN]),
        signature: [seed; 64],
    }
}

proptest! {
    #[test]
    fn decoding_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..2048)) {
        let _ = ShardFrame::decode(&bytes);
    }

    #[test]
    fn a_valid_frame_survives_truncation_checks(body in proptest::collection::vec(any::<u8>(), 0..64)) {
        let frame = ShardFrame::Bytes {
            key: key(2),
            nonce: nonce(3),
            digest: ShardDigest::of(&body),
            body: body.clone(),
            proof: proof(4),
        };
        let bytes = frame.encode().expect("encode");
        let decoded = ShardFrame::decode(&bytes).expect("decode");
        prop_assert_eq!(decoded.body(), &body[..]);
        prop_assert!(decoded.encode().expect("re-encode") == bytes);
    }
}
