// SPDX-License-Identifier: GPL-3.0-or-later
//! On-chain records of the contribution pallet (ADR-0007).
//!
//! Each type below is a *claim* the chain checks against a proof: a bond against a balance hold, a
//! dataset commitment against writer-signed shard anchors, a receipt against a recipient signature.

use frame_support::{pallet_prelude::ConstU32, BoundedVec};
use meshline_chain_primitives::Hash;

/// Maximum chunks in one shard's chunk tree, as far as a proof is concerned.
pub const MAX_CHUNKS_PER_SHARD: u32 = 1_048_576;
/// Maximum depth of a Merkle path the pallet will accept.
pub const MAX_PATH: u32 = 48;
/// Maximum ciphertext chunk a proof may carry (one 4 KiB PDP chunk).
pub const MAX_CHUNK: u32 = 4_096;
/// Maximum receipts in one batch extrinsic.
pub const MAX_RECEIPTS: u32 = 64;
/// Maximum shards a provider may commit or anchor in one call.
pub const MAX_SHARDS: u32 = 64;
/// Maximum providers tracked for the epoch close, which bounds the absence sweep.
pub const MAX_PROVIDERS: u32 = 512;
/// Maximum absent epochs remembered per provider.
pub const MAX_ABSENCES: u32 = 64;

/// A 4 KiB PDP chunk.
pub type Chunk = BoundedVec<u8, ConstU32<MAX_CHUNK>>;
/// A Merkle path.
pub type Path = BoundedVec<Hash, ConstU32<MAX_PATH>>;

/// What a provider has bonded, in units of the corresponding economy rate.
#[derive(
    Clone,
    Copy,
    PartialEq,
    Eq,
    Debug,
    Default,
    codec::Encode,
    codec::Decode,
    codec::DecodeWithMemTracking,
    codec::MaxEncodedLen,
    scale_info::TypeInfo,
)]
pub struct Bond {
    /// Concurrent relay circuit slots paid for.
    pub relay_slots: u32,
    /// GiB of declared storage capacity paid for.
    pub storage_gib: u32,
    /// Whether the activation bond is posted, which is what makes a new identity eligible.
    pub activated: bool,
}

impl Bond {
    /// No capacity at all: the gate every earning path checks.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.relay_slots == 0 && self.storage_gib == 0 && !self.activated
    }
}

/// The writer's signed handoff of one shard to one provider, plus the provider's ack.
///
/// The writer's signature is what makes the shard root legitimate: the chain never sees the
/// ciphertext, so only the party that produced it can say which root it has.
#[derive(
    Clone,
    PartialEq,
    Eq,
    Debug,
    codec::Encode,
    codec::Decode,
    codec::DecodeWithMemTracking,
    codec::MaxEncodedLen,
    scale_info::TypeInfo,
)]
pub struct ShardAnchor {
    /// Who handed the shard over.
    pub writer: AnchorSigner,
    /// Where in the provider's dataset the shard sits.
    pub index: u32,
    /// Merkle root of the shard's 4 KiB chunks.
    pub root: Hash,
    /// Chunks in that shard.
    pub chunks: u32,
    /// Whether the provider has acknowledged receipt.
    pub confirmed: bool,
}

/// A public key the writer signed a handoff with, carried inline so no account lookup is needed.
///
/// ADR-0002 §5 keeps settlement to one-time keys for the same reason: an anchor proves authorship
/// without pinning it to a long-lived identity on chain.
pub type AnchorSigner = [u8; 32];

/// A provider's dataset commitment for one epoch: the root over its writer-anchored shards.
#[derive(
    Clone,
    PartialEq,
    Eq,
    Debug,
    codec::Encode,
    codec::Decode,
    codec::DecodeWithMemTracking,
    codec::MaxEncodedLen,
    scale_info::TypeInfo,
)]
pub struct DatasetCommitment {
    /// Root over the shard roots, in anchor order.
    pub set_root: Hash,
    /// Number of shards covered.
    pub shards: u32,
    /// Chunks per shard, uniform across the set.
    pub chunks: u32,
    /// The epoch the commitment was made in.
    pub epoch: u32,
}

/// A recipient-signed relay receipt. No sender field, by design (`C-INC-5`).
#[derive(
    Clone,
    PartialEq,
    Eq,
    Debug,
    codec::Encode,
    codec::Decode,
    codec::DecodeWithMemTracking,
    codec::MaxEncodedLen,
    scale_info::TypeInfo,
)]
pub struct RelayReceipt {
    /// `BLAKE3(ciphertext)` of the envelope that was delivered.
    pub envelope: Hash,
    /// The relay's per-epoch receipt key the receipt was issued against.
    pub relay_epoch_key: Hash,
    /// Ciphertext bytes actually forwarded.
    pub bytes: u64,
    /// The epoch the delivery happened in; bounds the 72-hour submission window.
    pub epoch: u32,
    /// The recipient's one-time signing key.
    pub recipient_key: AnchorSigner,
    /// Ed25519 signature over the receipt digest.
    pub signature: [u8; 64],
}

/// A recipient-signed proof that it fetched its held envelope (ADR-0007 §4). Custody is not paid
/// without one: otherwise "I am holding it" would be free money.
#[derive(
    Clone,
    PartialEq,
    Eq,
    Debug,
    codec::Encode,
    codec::Decode,
    codec::DecodeWithMemTracking,
    codec::MaxEncodedLen,
    scale_info::TypeInfo,
)]
pub struct RetrievalReceipt<AccountId> {
    /// The envelope that was fetched.
    pub envelope: Hash,
    /// Its ciphertext size.
    pub bytes: u64,
    /// The epoch of the fetch.
    pub epoch: u32,
    /// Days of custody the recipient is vouching for.
    ///
    /// Signed, so a submitter cannot inflate the amount; the chain pays at most what the recipient
    /// attested and what the escrow still holds.
    pub days: u32,
    /// The custodian the recipient fetched from. Bound into the digest, so only that account is paid
    /// and a public copy of the receipt cannot be front-run by anyone else.
    pub custodian: AccountId,
    /// The recipient's one-time signing key.
    pub recipient_key: AnchorSigner,
    /// Ed25519 signature over the retrieval digest.
    pub signature: [u8; 64],
}

/// One sampled chunk with the two Merkle paths a verifier needs.
#[derive(
    Clone,
    PartialEq,
    Eq,
    Debug,
    codec::Encode,
    codec::Decode,
    codec::DecodeWithMemTracking,
    codec::MaxEncodedLen,
    scale_info::TypeInfo,
)]
pub struct ShardProof {
    /// Which shard was sampled.
    pub shard: u32,
    /// Which chunk inside it.
    pub leaf: u32,
    /// The chunk bytes themselves.
    pub chunk: Chunk,
    /// Path from the chunk to the shard root.
    pub leaf_path: Path,
    /// Path from the shard root to the dataset root.
    pub shard_path: Path,
}

/// What a receipt batch settles to once verified.
#[derive(
    Clone,
    Copy,
    PartialEq,
    Eq,
    Debug,
    codec::Encode,
    codec::Decode,
    codec::DecodeWithMemTracking,
    codec::MaxEncodedLen,
    scale_info::TypeInfo,
)]
pub struct ReceiptBatchRecord {
    /// Root over the batch's receipt leaves; anyone can prove membership against it.
    pub root: Hash,
    /// Receipts in the batch.
    pub count: u32,
    /// Total ciphertext bytes the batch claims.
    pub bytes: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unbonded_account_fails_the_gate() {
        assert!(Bond::default().is_empty());
        assert!(!Bond {
            relay_slots: 1,
            ..Default::default()
        }
        .is_empty());
        assert!(!Bond {
            storage_gib: 1,
            ..Default::default()
        }
        .is_empty());
        assert!(!Bond {
            activated: true,
            ..Default::default()
        }
        .is_empty());
    }
}
