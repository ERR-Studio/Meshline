// SPDX-License-Identifier: GPL-3.0-or-later
//! Challenge derivation for the Merkle proof-of-data-possession of ADR-0007 §2.
//!
//! The seed comes from public randomness nobody can steer: the epoch's start block hash mixed with
//! the provider's account. Anyone holding the block hash can recompute which chunks are being
//! asked for, which is what makes the audit free and needs no auditor.

use alloc::vec::Vec;

use crate::hash::{hash_parts, leaf_hash, Hash, CHALLENGE_DOMAIN};
use crate::merkle::verify_path;

/// A sampled position: which shard, and which chunk inside it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Sample {
    /// Index of the shard inside the provider's dataset commitment.
    pub shard: u32,
    /// Index of the 4 KiB chunk inside that shard.
    pub leaf: u32,
}

/// `seed = BLAKE3(0x03 ‖ epoch_start_block_hash ‖ provider)`.
#[must_use]
pub fn challenge_seed(epoch_start_block_hash: &Hash, provider: &[u8]) -> Hash {
    hash_parts(&[&[CHALLENGE_DOMAIN], epoch_start_block_hash, provider])
}

/// Deterministically draw `count` samples from `seed`.
///
/// Each counter value produces one 32-byte digest; the shard comes from its low half and the chunk
/// from its high half. Both are drawn from the same digest, so a provider cannot grind one field
/// while keeping the other fixed.
#[must_use]
pub fn samples(seed: &Hash, shards: u32, chunk_count: u32, count: u32) -> Vec<Sample> {
    let mut out = Vec::with_capacity(count as usize);
    if shards == 0 || chunk_count == 0 {
        return out;
    }
    for counter in 0..count {
        let digest = hash_parts(&[&[CHALLENGE_DOMAIN], seed, &counter.to_le_bytes()]);
        let low = u64::from_le_bytes(digest[0..8].try_into().unwrap_or([0; 8]));
        let high = u64::from_le_bytes(digest[8..16].try_into().unwrap_or([0; 8]));
        out.push(Sample {
            shard: (low % u64::from(shards)) as u32,
            leaf: (high % u64::from(chunk_count)) as u32,
        });
    }
    out
}

/// Check one sampled chunk against a shard root.
///
/// The caller supplies the chunk bytes and the sibling path the provider submitted; the leaf index
/// is bound into the leaf hash, so a chunk cannot be answered out of position.
#[must_use]
pub fn verify_sample(
    shard_root: &Hash,
    chunk_count: u32,
    sample: &Sample,
    chunk: &[u8],
    path: &[Hash],
) -> bool {
    if sample.leaf >= chunk_count {
        return false;
    }
    let leaf = leaf_hash(u64::from(sample.leaf), chunk);
    verify_path(
        shard_root,
        u64::from(chunk_count),
        u64::from(sample.leaf),
        &leaf,
        path,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::merkle::{chunk_root, sibling_path};

    const CHUNKS: [&[u8]; 9] = [
        b"chunk-0", b"chunk-1", b"chunk-2", b"chunk-3", b"chunk-4", b"chunk-5", b"chunk-6",
        b"chunk-7", b"chunk-8",
    ];

    #[test]
    fn sampling_is_deterministic_and_bounded() {
        let seed = challenge_seed(&[9u8; 32], b"provider");
        let first = samples(&seed, 16, 9, 8);
        let second = samples(&seed, 16, 9, 8);
        assert_eq!(first, second);
        assert_eq!(first.len(), 8);
        assert!(first.iter().all(|s| s.shard < 16 && s.leaf < 9));
    }

    #[test]
    fn a_different_seed_draws_different_chunks() {
        let a = samples(&challenge_seed(&[1u8; 32], b"p"), 8, 9, 8);
        let b = samples(&challenge_seed(&[2u8; 32], b"p"), 8, 9, 8);
        assert_ne!(a, b);
    }

    #[test]
    fn an_honest_proof_verifies_and_a_swapped_chunk_does_not() {
        let root = chunk_root(&CHUNKS);
        let leaf_refs: Vec<Hash> = CHUNKS
            .iter()
            .enumerate()
            .map(|(i, c)| leaf_hash(i as u64, c))
            .collect();
        let sample = Sample { shard: 0, leaf: 4 };
        let path = sibling_path(&leaf_refs, 4).expect("in range");
        assert!(verify_sample(&root, 9, &sample, CHUNKS[4], &path));
        assert!(!verify_sample(&root, 9, &sample, CHUNKS[5], &path));
        assert!(!verify_sample(
            &root,
            9,
            &Sample { shard: 0, leaf: 5 },
            CHUNKS[5],
            &path
        ));
    }

    #[test]
    fn an_empty_dataset_yields_no_samples() {
        assert!(samples(&[0u8; 32], 0, 9, 8).is_empty());
        assert!(samples(&[0u8; 32], 4, 0, 8).is_empty());
    }
}
