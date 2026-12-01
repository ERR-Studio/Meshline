// SPDX-License-Identifier: GPL-3.0-or-later
//! Property tests for the Merkle-PDP building blocks (`B3`: crypto paths get property tests).
//!
//! The unit tests pin the shapes; these push random leaf sets, indices and tampering at the same
//! code to make sure nothing depends on a lucky tree size.

use meshline_chain_primitives::hash::{leaf_hash, Hash};
use meshline_chain_primitives::merkle::{merkle_root, sibling_path, verify_path};
use meshline_chain_primitives::pdp::{challenge_seed, samples};

use proptest::prelude::*;

fn leaf_set(seeds: &[u64]) -> Vec<Hash> {
    seeds
        .iter()
        .enumerate()
        .map(|(i, seed)| leaf_hash(i as u64, &seed.to_le_bytes()))
        .collect()
}

proptest! {
    #[test]
    fn every_leaf_proves_membership(seeds in prop::collection::vec(any::<u64>(), 1..48)) {
        let leaves = leaf_set(&seeds);
        let root = merkle_root(&leaves);
        let count = leaves.len() as u64;
        for (index, leaf) in leaves.iter().enumerate() {
            let path = sibling_path(&leaves, index).expect("index in range");
            prop_assert!(verify_path(&root, count, index as u64, leaf, &path));
        }
    }

    #[test]
    fn a_tampered_leaf_never_verifies(
        seeds in prop::collection::vec(any::<u64>(), 1..24),
        index in 0usize..24,
    ) {
        let leaves = leaf_set(&seeds);
        let index = index % leaves.len();
        let root = merkle_root(&leaves);
        let path = sibling_path(&leaves, index).expect("index in range");
        let forged = leaf_hash(index as u64, b"not-the-chunk");
        prop_assert!(!verify_path(&root, leaves.len() as u64, index as u64, &forged, &path));
    }

    #[test]
    fn a_path_never_verifies_under_another_root(
        left in prop::collection::vec(any::<u64>(), 1..16),
        right in prop::collection::vec(any::<u64>(), 1..16),
    ) {
        let a = leaf_set(&left);
        let b = leaf_set(&right);
        let index = 0;
        let path = sibling_path(&a, index).expect("in range");
        prop_assert!(!verify_path(&merkle_root(&b), a.len() as u64, 0, &a[0], &path));
    }

    #[test]
    fn samples_stay_inside_the_dataset(
        seed_byte in any::<u8>(),
        shards in 1u32..64,
        chunks in 1u32..256,
        count in 1u32..16,
    ) {
        let seed = challenge_seed(&[seed_byte; 32], b"provider");
        let drawn = samples(&seed, shards, chunks, count);
        prop_assert_eq!(drawn.len(), count as usize);
        for sample in &drawn {
            prop_assert!(sample.shard < shards);
            prop_assert!(sample.leaf < chunks);
        }
        prop_assert_eq!(&drawn, &samples(&seed, shards, chunks, count));
    }
}
