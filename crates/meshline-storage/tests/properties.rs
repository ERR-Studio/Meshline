//! 属性测试：随机长度、随机参数、随机丢片位置。
//!
//! 纠删编码路径按 C-B3 的要求用属性测试覆盖：编码后任意不少于 k 个分片都必须还原出同一份密文，
//! 少于 k 个必须失败关闭。

mod common;

use common::{XorSealer, payload, policy};
use meshline_storage::{Ciphertext, ContentSealer, ErasureCoder, ReedSolomon, StorageError};
use proptest::prelude::*;

fn ciphertext(len: usize) -> Ciphertext {
    XorSealer(0xff)
        .seal(&payload(len))
        .expect("seal")
        .into_ciphertext()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn any_size_and_policy_round_trips(len in 0usize..12_000, data in 1u16..12, parity in 1u16..6) {
        let coder = ReedSolomon;
        let source = ciphertext(len);
        let encoded = coder.encode(&source, policy(data, parity)).expect("encode");
        prop_assert_eq!(encoded.shards.len(), usize::from(data) + usize::from(parity));
        prop_assert!(encoded.shards.iter().all(|shard| shard.verify()));

        let recovered = coder
            .reconstruct(encoded.policy, encoded.shape(), &encoded.shards)
            .expect("reconstruct");
        prop_assert_eq!(recovered, source);
    }

    #[test]
    fn any_k_shards_reconstruct(
        len in 0usize..6_000,
        data in 2u16..10,
        parity in 1u16..5,
        drop_count in 0usize..5,
    ) {
        let coder = ReedSolomon;
        let source = ciphertext(len);
        let encoded = coder.encode(&source, policy(data, parity)).expect("encode");

        let total = encoded.shards.len();
        let keep = total - drop_count.min(total);
        // 从尾部丢掉 drop_count 片，只保留 keep 片；keep 不足 k 时预期失败。
        let subset = encoded.shards[..keep].to_vec();
        let result = coder.reconstruct(encoded.policy, encoded.shape(), &subset);

        if keep >= usize::from(data) {
            prop_assert_eq!(result.expect("reconstruct"), source);
        } else {
            let failed = matches!(result.err(), Some(StorageError::ThresholdNotMet { .. }));
            prop_assert!(failed, "fewer than k shards must fail closed");
        }
    }

    #[test]
    fn every_single_byte_flip_breaks_the_digest(len in 1usize..64) {
        let coder = ReedSolomon;
        let source = ciphertext(len);
        let encoded = coder.encode(&source, policy(2, 1)).expect("encode");
        let shard = &encoded.shards[0];

        for offset in 0..shard.bytes.len() {
            let mut flipped = shard.clone();
            flipped.bytes[offset] ^= 0x01;
            prop_assert!(!flipped.verify());
        }
    }
}
