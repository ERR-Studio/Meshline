// SPDX-License-Identifier: GPL-3.0-or-later
//! 线协议的定值与边界：每种用途都要原样回环，越界、撒谎的长度与未知用途都要被拒。

use super::{
    KIND_ABSENT, KIND_BYTES, KIND_CORRUPT, KIND_DELETE, KIND_GET, KIND_PUT, KIND_REFUSED,
    KIND_STORED, MAX_FRAME, NONCE_LEN, Refusal, ShardFrame, ShardProof, key_bytes, max_body,
    transcript,
};
use crate::{shard::ShardDigest, store::ShardKey};
use meshline_core::{BlobId, DeviceId};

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

fn everything() -> Vec<ShardFrame> {
    let key = key(4);
    let digest = ShardDigest::of(b"payload");
    vec![
        ShardFrame::Put {
            key,
            nonce: nonce(1),
            digest,
            body: b"payload".to_vec(),
            proof: proof(9),
        },
        ShardFrame::Get {
            key,
            nonce: nonce(2),
            digest,
            proof: proof(9),
        },
        ShardFrame::Delete {
            key,
            nonce: nonce(3),
            proof: proof(9),
        },
        ShardFrame::Stored {
            key,
            nonce: nonce(4),
            durable: true,
            proof: proof(8),
        },
        ShardFrame::Bytes {
            key,
            nonce: nonce(5),
            digest,
            body: b"payload".to_vec(),
            proof: proof(8),
        },
        ShardFrame::Absent {
            key,
            nonce: nonce(6),
            proof: proof(8),
        },
        ShardFrame::Refused {
            key,
            nonce: nonce(7),
            refusal: Refusal::Quota,
            proof: proof(8),
        },
        ShardFrame::Corrupt {
            key,
            nonce: nonce(8),
            proof: proof(8),
        },
    ]
}

#[test]
fn every_kind_roundtrips() {
    for frame in everything() {
        let bytes = frame.encode().expect("encode");
        let decoded = ShardFrame::decode(&bytes).expect("decode");
        assert_eq!(
            decoded,
            frame,
            "kind {} did not survive the wire",
            frame.kind()
        );
        assert_eq!(decoded.kind(), frame.kind());
    }
}

#[test]
fn every_refusal_roundtrips() {
    for refusal in [
        Refusal::Quota,
        Refusal::Untrusted,
        Refusal::Malformed,
        Refusal::EraseForbidden,
        Refusal::Unavailable,
    ] {
        let frame = ShardFrame::Refused {
            key: key(0),
            nonce: nonce(0),
            refusal,
            proof: proof(0),
        };
        let decoded = ShardFrame::decode(&frame.encode().expect("encode")).expect("decode");
        assert_eq!(decoded, frame);
    }
}

#[test]
fn the_kinds_are_the_ones_the_protocol_names() {
    let kinds: Vec<u8> = everything().iter().map(ShardFrame::kind).collect();
    assert_eq!(
        kinds,
        vec![
            KIND_PUT,
            KIND_GET,
            KIND_DELETE,
            KIND_STORED,
            KIND_BYTES,
            KIND_ABSENT,
            KIND_REFUSED,
            KIND_CORRUPT,
        ]
    );
}

#[test]
fn a_body_larger_than_one_frame_is_refused_at_the_encoder() {
    let frame = ShardFrame::Put {
        key: key(1),
        nonce: nonce(1),
        digest: ShardDigest::of(&[]),
        body: vec![0xa5; MAX_FRAME],
        proof: proof(1),
    };
    assert!(
        frame.encode().is_err(),
        "an oversized shard must not encode"
    );
    assert!(
        max_body() < MAX_FRAME,
        "the shard ceiling leaves room for the fields"
    );
}

#[test]
fn a_length_prefix_that_lies_is_rejected() {
    let mut bytes = everything()[0].encode().expect("encode");
    let declared = u32::from_be_bytes([bytes[2], bytes[3], bytes[4], bytes[5]]);
    bytes[2..6].copy_from_slice(&(declared + 1).to_be_bytes());
    assert!(ShardFrame::decode(&bytes).is_err());
}

#[test]
fn an_unknown_kind_is_rejected_rather_than_guessed() {
    let mut bytes = everything()[0].encode().expect("encode");
    bytes[0] = 0x7f;
    assert!(ShardFrame::decode(&bytes).is_err());
}

#[test]
fn a_wrong_version_is_rejected() {
    let mut bytes = everything()[0].encode().expect("encode");
    bytes[1] = 9;
    assert!(ShardFrame::decode(&bytes).is_err());
}

#[test]
fn a_frame_over_the_limit_is_rejected_before_parsing() {
    let bytes = vec![KIND_PUT, 1, 0x00, 0xff, 0xff, 0xff];
    assert!(ShardFrame::decode(&bytes).is_err());
    assert!(bytes.len() < MAX_FRAME);
}

#[test]
fn the_transcript_separates_kinds_keys_and_nonces() {
    let digest = ShardDigest::of(b"x");
    let a = transcript(KIND_PUT, &key(0), &nonce(1), &digest, &[]);
    let b = transcript(KIND_GET, &key(0), &nonce(1), &digest, &[]);
    let c = transcript(KIND_PUT, &key(1), &nonce(1), &digest, &[]);
    let d = transcript(KIND_PUT, &key(0), &nonce(2), &digest, &[]);
    assert_ne!(a, b);
    assert_ne!(a, c);
    assert_ne!(a, d);
    assert_eq!(key_bytes(&key(0)).len(), super::KEY_LEN);
}
