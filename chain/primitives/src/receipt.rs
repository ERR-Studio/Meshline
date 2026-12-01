//! Receipt leaves and the on-chain half of the 72-hour rule (ADR-0002 §5, ADR-0007 §3–4).
//!
//! A receipt is signed by the party that received service, and it deliberately carries no sender
//! field: `work_id`, bytes and epoch are enough to pay, and nothing enough to draw a
//! communication graph (`C-INC-5`, `C-SEC-6`).

use crate::config::{EconomyConfig, SECONDS_PER_DAY};
use crate::hash::{hash_parts, Hash, RECEIPT_DOMAIN};
use crate::merkle::merkle_root;

/// Leaf of a relay delivery receipt:
/// `BLAKE3(0x02 ‖ envelope_id ‖ relay_epoch_key ‖ bytes ‖ epoch)`.
#[must_use]
pub fn relay_receipt_leaf(
    envelope_id: &Hash,
    relay_epoch_key: &Hash,
    bytes: u64,
    epoch: u32,
) -> Hash {
    hash_parts(&[
        &[RECEIPT_DOMAIN],
        envelope_id,
        relay_epoch_key,
        &bytes.to_le_bytes(),
        &epoch.to_le_bytes(),
    ])
}

/// Leaf of a custody retrieval receipt, signed by the recipient that fetched its envelope.
#[must_use]
pub fn retrieval_receipt_leaf(envelope_id: &Hash, bytes: u64, epoch: u32) -> Hash {
    hash_parts(&[
        &[RECEIPT_DOMAIN],
        b"custody",
        envelope_id,
        &bytes.to_le_bytes(),
        &epoch.to_le_bytes(),
    ])
}

/// The root a batch of receipts is submitted under.
#[must_use]
pub fn receipt_root(leaves: &[Hash]) -> Hash {
    merkle_root(leaves)
}

/// Number of whole epochs in the submission window (72 hours is three one-day epochs).
#[must_use]
pub const fn window_epochs(cfg: &EconomyConfig) -> u32 {
    (cfg.receipt_window_secs / SECONDS_PER_DAY) as u32
}

/// Epochs after which an unsubmitted receipt is void and the escrow refunds instead.
#[must_use]
pub const fn void_epochs(cfg: &EconomyConfig) -> u32 {
    (cfg.receipt_void_secs / SECONDS_PER_DAY) as u32
}

/// Whether a receipt for `receipt_epoch` may still settle at `current_epoch`.
///
/// True while the 72-hour window is open; after that and before voidness a late receipt is still
/// refused, which is what keeps the escrow refund deterministic.
#[must_use]
pub const fn within_window(cfg: &EconomyConfig, receipt_epoch: u32, current_epoch: u32) -> bool {
    current_epoch >= receipt_epoch && current_epoch - receipt_epoch <= window_epochs(cfg)
}

/// Whether a receipt for `receipt_epoch` is beyond redemption at `current_epoch`.
#[must_use]
pub const fn is_void(cfg: &EconomyConfig, receipt_epoch: u32, current_epoch: u32) -> bool {
    current_epoch.saturating_sub(receipt_epoch) > void_epochs(cfg)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> EconomyConfig {
        EconomyConfig::ratified()
    }

    #[test]
    fn the_window_is_three_days() {
        assert_eq!(window_epochs(&cfg()), 3);
        assert_eq!(void_epochs(&cfg()), 30);
    }

    #[test]
    fn a_receipt_settles_inside_the_window_only() {
        assert!(within_window(&cfg(), 10, 10));
        assert!(within_window(&cfg(), 10, 13));
        assert!(!within_window(&cfg(), 10, 14));
        assert!(
            !within_window(&cfg(), 10, 9),
            "a future epoch is not a receipt"
        );
        assert!(!is_void(&cfg(), 10, 40));
        assert!(is_void(&cfg(), 10, 41));
    }

    #[test]
    fn receipt_leaves_are_domain_separated_and_bind_every_field() {
        let envelope = [1u8; 32];
        let key = [2u8; 32];
        let base = relay_receipt_leaf(&envelope, &key, 1024, 7);
        assert_ne!(base, relay_receipt_leaf(&envelope, &key, 1025, 7));
        assert_ne!(base, relay_receipt_leaf(&envelope, &key, 1024, 8));
        assert_ne!(base, relay_receipt_leaf(&key, &envelope, 1024, 7));
        assert_ne!(base, retrieval_receipt_leaf(&envelope, 1024, 7));
    }

    #[test]
    fn a_batch_root_covers_every_receipt() {
        let leaves = [
            relay_receipt_leaf(&[1u8; 32], &[9u8; 32], 512, 3),
            relay_receipt_leaf(&[2u8; 32], &[9u8; 32], 512, 3),
        ];
        let root = receipt_root(&leaves);
        assert_eq!(root, receipt_root(&leaves));
        assert_ne!(root, receipt_root(&leaves[..1]));
    }
}
