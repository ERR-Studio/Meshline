// SPDX-License-Identifier: GPL-3.0-or-later
//! Signature checks for receipts and shard handoffs.
//!
//! Ed25519 is fixed by ADR-0006. The pallet verifies a *one-time* public key carried inside the
//! proof rather than resolving an account: ADR-0002 §5 asks for exactly that, so a settlement
//! record cannot be tied back to a long-lived identity.

use codec::Encode;
use meshline_chain_primitives::receipt;
use sp_runtime::traits::Verify;

use crate::types::{AnchorSigner, RelayReceipt, RetrievalReceipt, ShardAnchor};

/// The digest a recipient signs for a relay receipt: the receipt's Merkle leaf.
#[must_use]
pub fn relay_digest(receipt: &RelayReceipt) -> [u8; 32] {
    receipt::relay_receipt_leaf(
        &receipt.envelope,
        &receipt.relay_epoch_key,
        receipt.bytes,
        receipt.epoch,
    )
}

/// Check the recipient's signature on a relay receipt.
#[must_use]
pub fn verify_relay_receipt(receipt: &RelayReceipt) -> bool {
    verify(
        &receipt.recipient_key,
        &relay_digest(receipt),
        &receipt.signature,
    )
}

/// The digest a recipient signs to claim it retrieved a held envelope.
#[must_use]
pub fn retrieval_digest<AccountId: Encode>(receipt: &RetrievalReceipt<AccountId>) -> [u8; 32] {
    receipt::retrieval_receipt_leaf(
        &receipt.envelope,
        receipt.bytes,
        receipt.epoch,
        receipt.days,
        &receipt.custodian.encode(),
    )
}

/// Check the recipient's signature on a custody retrieval receipt.
#[must_use]
pub fn verify_retrieval_receipt<AccountId: Encode>(receipt: &RetrievalReceipt<AccountId>) -> bool {
    verify(
        &receipt.recipient_key,
        &retrieval_digest(receipt),
        &receipt.signature,
    )
}

/// The digest a writer signs when handing a shard to a provider.
#[must_use]
pub fn anchor_digest(provider: &[u8], anchor: &ShardAnchor) -> [u8; 32] {
    meshline_chain_primitives::hash_parts(&[
        b"meshline/shard-handoff",
        provider,
        &anchor.index.to_le_bytes(),
        &anchor.root,
        &anchor.chunks.to_le_bytes(),
    ])
}

/// Check a writer's signature on a shard handoff.
#[must_use]
pub fn verify_anchor(
    provider: &[u8],
    signer: &AnchorSigner,
    anchor: &ShardAnchor,
    signature: &[u8; 64],
) -> bool {
    verify(signer, &anchor_digest(provider, anchor), signature)
}

fn verify(key: &AnchorSigner, message: &[u8], signature: &[u8; 64]) -> bool {
    let signature = sp_core::ed25519::Signature::from_raw(*signature);
    let public = sp_core::ed25519::Public::from_raw(*key);
    Verify::verify(&signature, message, &public)
}
