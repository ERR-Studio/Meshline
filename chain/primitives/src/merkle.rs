// SPDX-License-Identifier: GPL-3.0-or-later
//! Merkle root, sibling path and path verification.
//!
//! Shape: leaves are paired left to right; an unpaired trailing node is **promoted** unchanged to
//! the next level rather than duplicated. Promotion is the RFC 9162 shape, and it is why
//! verification needs the leaf count: without it, a promoted path and its duplicate-last twin are
//! indistinguishable, which is exactly the ambiguity that makes duplicate-last trees forgeable.

use alloc::vec::Vec;

use crate::hash::{leaf_hash, node_hash, Hash};

/// Root over an ordered leaf set. An empty set has a fixed, non-empty root so a missing dataset
/// can never be confused with a root of all zeroes.
#[must_use]
pub fn merkle_root(leaves: &[Hash]) -> Hash {
    if leaves.is_empty() {
        return node_hash(&[0u8; 32], &[0u8; 32]);
    }
    let mut level: Vec<Hash> = leaves.to_vec();
    while level.len() > 1 {
        level = promote_level(&level);
    }
    level[0]
}

/// Root of the 4 KiB chunk tree of one shard: `leaf_i = BLAKE3(0x00 ‖ i ‖ chunk_i)`.
#[must_use]
pub fn chunk_root(chunks: &[&[u8]]) -> Hash {
    let leaves: Vec<Hash> = chunks
        .iter()
        .enumerate()
        .map(|(i, chunk)| leaf_hash(i as u64, chunk))
        .collect();
    merkle_root(&leaves)
}

/// Sibling hashes from the leaf up to (but excluding) the root.
///
/// `None` when `index` is out of range. The path consumes no entry for a promoted node.
#[must_use]
pub fn sibling_path(leaves: &[Hash], index: usize) -> Option<Vec<Hash>> {
    if index >= leaves.len() {
        return None;
    }
    let mut path = Vec::new();
    let mut level: Vec<Hash> = leaves.to_vec();
    let mut idx = index;
    while level.len() > 1 {
        let promoted = idx == level.len() - 1 && level.len() % 2 == 1;
        if !promoted {
            path.push(level[idx ^ 1]);
        }
        level = promote_level(&level);
        idx /= 2;
    }
    Some(path)
}

/// Check that `leaf` sits at `index` in a tree of `leaf_count` leaves whose root is `root`.
#[must_use]
pub fn verify_path(root: &Hash, leaf_count: u64, index: u64, leaf: &Hash, path: &[Hash]) -> bool {
    if leaf_count == 0 || index >= leaf_count {
        return false;
    }
    let mut cursor = *leaf;
    let mut idx = index;
    let mut width = leaf_count;
    let mut path = path.iter();
    while width > 1 {
        let promoted = idx == width - 1 && width % 2 == 1;
        if !promoted {
            let Some(sibling) = path.next() else {
                return false;
            };
            cursor = if idx.is_multiple_of(2) {
                node_hash(&cursor, sibling)
            } else {
                node_hash(sibling, &cursor)
            };
        }
        idx /= 2;
        width = width.div_ceil(2);
    }
    path.next().is_none() && cursor == *root
}

/// Recompute the root implied by `leaf` at `index` and its sibling `path`.
///
/// The PDP verifier needs the shard root before it can check it against the dataset root, and this
/// is the fold that produces it. Returns `None` when the path is shorter than the tree height.
#[must_use]
pub fn compute_root(leaf_count: u64, index: u64, leaf: &Hash, path: &[Hash]) -> Option<Hash> {
    if leaf_count == 0 || index >= leaf_count {
        return None;
    }
    let mut cursor = *leaf;
    let mut idx = index;
    let mut width = leaf_count;
    let mut path = path.iter();
    while width > 1 {
        let promoted = idx == width - 1 && width % 2 == 1;
        if !promoted {
            let sibling = path.next()?;
            cursor = if idx.is_multiple_of(2) {
                node_hash(&cursor, sibling)
            } else {
                node_hash(sibling, &cursor)
            };
        }
        idx /= 2;
        width = width.div_ceil(2);
    }
    if path.next().is_some() {
        None
    } else {
        Some(cursor)
    }
}

fn promote_level(level: &[Hash]) -> Vec<Hash> {
    let mut next = Vec::with_capacity(level.len().div_ceil(2));
    for pair in level.chunks(2) {
        if let [left, right] = pair {
            next.push(node_hash(left, right));
        } else if let [only] = pair {
            next.push(*only);
        }
    }
    next
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaves(n: usize) -> Vec<Hash> {
        (0..n).map(|i| leaf_hash(i as u64, &[i as u8; 8])).collect()
    }

    #[test]
    fn every_leaf_verifies_in_trees_of_every_small_size() {
        for n in 1..=17usize {
            let set = leaves(n);
            let root = merkle_root(&set);
            for (index, leaf) in set.iter().enumerate() {
                let path = sibling_path(&set, index).expect("index in range");
                assert!(
                    verify_path(&root, n as u64, index as u64, leaf, &path),
                    "n={n} i={index}"
                );
            }
        }
    }

    #[test]
    fn wrong_leaf_or_index_is_rejected() {
        let set = leaves(9);
        let root = merkle_root(&set);
        let path = sibling_path(&set, 3).expect("in range");
        assert!(!verify_path(&root, 9, 3, &set[4], &path));
        assert!(!verify_path(&root, 9, 4, &set[4], &path));
        assert!(
            !verify_path(&root, 8, 3, &set[3], &path),
            "wrong size must not verify"
        );
    }

    #[test]
    fn empty_tree_root_is_not_the_zero_hash() {
        assert_ne!(merkle_root(&[]), [0u8; 32]);
    }
}
