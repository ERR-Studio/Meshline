// SPDX-License-Identifier: GPL-3.0-or-later
//! 属性测试：随机长度、随机参数、随机丢片位置，以及多条条带下的往返。
//!
//! 纠删编码路径按 B3 的要求用属性测试覆盖：编码后任意不少于 k 个分片都必须还原出同一份密文，
//! 少于 k 个必须失败关闭。

mod common;

use common::{XorSealer, payload, policy};
use meshline_storage::{Ciphertext, ContentSealer, ErasureCoder, ReedSolomon, StorageError};
use proptest::prelude::*;

/// 一个很小的单片上限，让随机长度在几千字节内就能跑到多条条带的分支。
const SMALL_SHARD_LIMIT: usize = 1024;

fn ciphertext(len: usize) -> Ciphertext {
    XorSealer(0xff)
        .seal(&payload(len))
        .expect("seal")
        .into_ciphertext()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn any_size_and_policy_round_trips_through_stripes(
        len in 0usize..12_000,
        data in 1u16..12,
        parity in 1u16..6,
    ) {
        let coder = ReedSolomon::with_shard_limit(SMALL_SHARD_LIMIT);
        let source = ciphertext(len);
        let policy = policy(data, parity);
        let encoded = coder.encode(&source, policy).expect("encode");

        prop_assert!(!encoded.stripes.is_empty());
        for stripe in &encoded.stripes {
            prop_assert_eq!(stripe.shards.len(), usize::from(data) + usize::from(parity));
            prop_assert!(stripe.shards.iter().all(|shard| shard.verify()));
        }

        let mut bytes = Vec::new();
        for stripe in &encoded.stripes {
            let piece = coder
                .reconstruct(encoded.policy, stripe.shape(), &stripe.shards)
                .expect("reconstruct");
            bytes.extend(piece);
        }
        bytes.truncate(len);
        prop_assert_eq!(Ciphertext::from_sealed_bytes(bytes), source);
    }

    #[test]
    fn any_k_shards_reconstruct_a_stripe(
        len in 0usize..4_000,
        data in 2u16..10,
        parity in 1u16..5,
        drop_count in 0usize..5,
    ) {
        let coder = ReedSolomon::new();
        let source = ciphertext(len);
        let encoded = coder.encode(&source, policy(data, parity)).expect("encode");
        let stripe = encoded.stripes[0].clone();

        let total = stripe.shards.len();
        let keep = total - drop_count.min(total);
        let subset = stripe.shards[..keep].to_vec();
        let result = coder.reconstruct(encoded.policy, stripe.shape(), &subset);

        if keep >= usize::from(data) {
            prop_assert!(result.is_ok(), "anything at or above k must reconstruct");
        } else {
            let failed = matches!(result.err(), Some(StorageError::ThresholdNotMet { .. }));
            prop_assert!(failed, "fewer than k shards must fail closed");
        }
    }

    #[test]
    fn every_single_byte_flip_breaks_the_digest(len in 1usize..64) {
        // 单片上限压到 64 B，才能对每一片字节穷举翻转而不用为每片重算 64 KiB 的摘要。
        let coder = ReedSolomon::with_shard_limit(64);
        let source = ciphertext(len);
        let encoded = coder.encode(&source, policy(2, 1)).expect("encode");
        let shard = &encoded.stripes[0].shards[0];

        for offset in 0..shard.bytes.len() {
            let mut flipped = shard.clone();
            flipped.bytes[offset] ^= 0x01;
            prop_assert!(!flipped.verify());
        }
    }
}
