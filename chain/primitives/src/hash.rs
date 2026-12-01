// SPDX-License-Identifier: GPL-3.0-or-later
//! The one hash function and the domain prefixes the chain uses.
//!
//! ADR-0007 §2 fixes the shape so that a full node can recompute any root for free:
//!
//! ```text
//! leaf_i   = BLAKE3(0x00 ‖ i ‖ chunk_i)
//! node     = BLAKE3(0x01 ‖ left ‖ right)
//! receipt  = BLAKE3(0x02 ‖ envelope_id ‖ relay_epoch_key ‖ bytes ‖ epoch)
//! seed     = BLAKE3(0x03 ‖ epoch_start_block_hash ‖ provider)
//! ```
//!
//! SHA-family hashes are not used: ADR-0006 fixes BLAKE3 for the whole project, and a runtime
//! that hashed with something else could not check a proof produced by a client.

/// A 32-byte digest. Same width as `sp_core::H256` so the runtime can convert for free.
pub type Hash = [u8; 32];

/// Domain prefix of a data leaf.
pub const LEAF_DOMAIN: u8 = 0x00;
/// Domain prefix of an internal Merkle node.
pub const NODE_DOMAIN: u8 = 0x01;
/// Domain prefix of a relay or custody receipt leaf.
pub const RECEIPT_DOMAIN: u8 = 0x02;
/// Domain prefix of a challenge seed.
pub const CHALLENGE_DOMAIN: u8 = 0x03;
/// Domain prefix of a recipient-key commitment.
pub const RECIPIENT_DOMAIN: u8 = 0x04;
/// Domain prefix of a relay's per-epoch receipt key.
pub const RELAY_KEY_DOMAIN: u8 = 0x05;

/// BLAKE3 over the concatenation of `parts`.
///
/// Streamed rather than concatenated into a buffer, so no allocation is needed inside the runtime.
#[must_use]
pub fn hash_parts(parts: &[&[u8]]) -> Hash {
    let mut hasher = blake3::Hasher::new();
    for part in parts {
        hasher.update(part);
    }
    *hasher.finalize().as_bytes()
}

/// `leaf_i = BLAKE3(0x00 ‖ i ‖ chunk_i)`, with `i` little-endian.
///
/// The index is part of the leaf so a provider cannot answer a challenge for chunk `i` with the
/// bytes of chunk `j` and a recycled path.
#[must_use]
pub fn leaf_hash(index: u64, chunk: &[u8]) -> Hash {
    hash_parts(&[&[LEAF_DOMAIN], &index.to_le_bytes(), chunk])
}

/// `BLAKE3(0x01 ‖ left ‖ right)`.
#[must_use]
pub fn node_hash(left: &Hash, right: &Hash) -> Hash {
    hash_parts(&[&[NODE_DOMAIN], left, right])
}

/// BLAKE3 with no domain prefix, for keying storage that is not part of a proof tree.
#[must_use]
pub fn opaque_hash(parts: &[&[u8]]) -> Hash {
    hash_parts(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaf_hash_depends_on_index_and_bytes() {
        assert_ne!(leaf_hash(0, b"block"), leaf_hash(1, b"block"));
        assert_ne!(leaf_hash(0, b"block"), leaf_hash(0, b"blocK"));
        assert_eq!(leaf_hash(3, b"block"), leaf_hash(3, b"block"));
    }

    #[test]
    fn domains_are_separated() {
        let a = leaf_hash(0, b"payload");
        let b = node_hash(&[0u8; 32], &[0u8; 32]);
        assert_ne!(a, b);
        // A leaf never equals the same bytes hashed as a receipt payload.
        assert_ne!(
            hash_parts(&[&[LEAF_DOMAIN], b"payload"]),
            hash_parts(&[&[RECEIPT_DOMAIN], b"payload"])
        );
    }
}
