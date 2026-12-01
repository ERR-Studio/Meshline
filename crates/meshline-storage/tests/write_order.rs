// SPDX-License-Identifier: GPL-3.0-or-later
//! 写入顺序的凭证（C-STO-2、C-SEC-5）：记录型测试双证明编码器只见密文。
//!
//! 这些断言是规格里那条不可回退顺序的可执行版本：先密封、后编码，编码器的入参只能是密文，
//! 分片里也不会出现任何明文片段。

mod common;

use common::done;
use common::nodes;
use common::{Call, Recorder, RecordingCoder, RecordingSealer, XorSealer, payload, policy};
use meshline_storage::{
    CountingBlobIds, InMemoryShardStore, ReedSolomon, StorageService, seal_and_encode,
};
use std::sync::Arc;

const KEY: u8 = 0xff;

#[test]
fn the_coder_sees_ciphertext_only_and_only_after_sealing() {
    let recorder = Recorder::default();
    let sealer = RecordingSealer {
        recorder: recorder.clone(),
        inner: XorSealer(KEY),
    };
    let coder = RecordingCoder {
        recorder: recorder.clone(),
        inner: ReedSolomon::new(),
    };
    let plaintext = payload(4096);

    let encoded = seal_and_encode(&sealer, &coder, policy(10, 4), &plaintext).expect("write");

    assert_eq!(
        recorder.calls(),
        vec![
            Call::Seal(plaintext.clone()),
            Call::Encode(plaintext.iter().map(|byte| byte ^ KEY).collect::<Vec<_>>()),
        ],
        "the sealer must run first and the coder must receive its output"
    );
    assert_eq!(
        encoded.stripes.len(),
        1,
        "a 4 KiB object is a single stripe"
    );
    assert_eq!(encoded.stripes[0].shards.len(), 14);
    assert_eq!(encoded.ciphertext_len, plaintext.len());
}

#[test]
fn no_plaintext_leaves_the_sealer_boundary() {
    let plaintext = payload(8192);
    let encoded = seal_and_encode(
        &XorSealer(KEY),
        &ReedSolomon::new(),
        policy(10, 4),
        &plaintext,
    )
    .expect("write");

    let window = &plaintext[..32];
    for shard in encoded.stripes.iter().flat_map(|stripe| &stripe.shards) {
        assert!(
            !shard
                .bytes
                .windows(window.len())
                .any(|chunk| chunk == window),
            "shard {} contains a plaintext fragment",
            shard.index
        );
    }
}

#[test]
fn the_service_also_seals_before_it_shards() {
    let recorder = Recorder::default();
    let sealer = RecordingSealer {
        recorder: recorder.clone(),
        inner: XorSealer(KEY),
    };
    let coder = RecordingCoder {
        recorder: recorder.clone(),
        inner: ReedSolomon::new(),
    };
    let service = StorageService::new(
        Arc::new(coder),
        Arc::new(InMemoryShardStore::new()),
        Arc::new(CountingBlobIds::new()),
        nodes(6),
        42,
    );
    let plaintext = payload(1024);

    let manifest = done(service.store_plaintext(&sealer, &plaintext, policy(4, 4))).expect("store");

    let encoded = recorder.encoded_inputs();
    assert_eq!(encoded.len(), 1);
    assert_eq!(
        encoded[0],
        plaintext.iter().map(|b| b ^ KEY).collect::<Vec<_>>()
    );
    assert_eq!(manifest.policy, policy(4, 4));
    assert_eq!(manifest.stripes[0].slots.len(), 8);
}

#[test]
fn a_failed_seal_never_reaches_the_coder() {
    struct Refusing(Recorder);

    impl meshline_storage::ContentSealer for Refusing {
        fn seal(
            &self,
            plaintext: &[u8],
        ) -> Result<meshline_storage::Sealed, meshline_storage::StorageError> {
            self.0.push(Call::Seal(plaintext.to_vec()));
            Err(meshline_storage::StorageError::Encrypt {
                reason: "no content key",
            })
        }

        fn open(
            &self,
            _sealed: &meshline_storage::Ciphertext,
        ) -> Result<Vec<u8>, meshline_storage::StorageError> {
            Err(meshline_storage::StorageError::Decrypt {
                reason: "no content key",
            })
        }
    }

    let recorder = Recorder::default();
    let coder = RecordingCoder {
        recorder: recorder.clone(),
        inner: ReedSolomon::new(),
    };
    let error = seal_and_encode(&Refusing(recorder.clone()), &coder, policy(2, 1), b"plain").err();

    assert!(matches!(
        error,
        Some(meshline_storage::StorageError::Encrypt { .. })
    ));
    assert_eq!(recorder.calls(), vec![Call::Seal(b"plain".to_vec())]);
}
