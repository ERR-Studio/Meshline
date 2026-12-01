// SPDX-License-Identifier: GPL-3.0-or-later
//! Receipt leaves and the on-chain half of the 72-hour rule (ADR-0002 §5, ADR-0007 §3–4).
//!
//! A receipt is signed by the party that received service, and it deliberately carries no sender
//! field: `work_id`, bytes and epoch are enough to pay, and nothing enough to draw a
//! communication graph (`C-INC-5`, `C-SEC-6`).

use crate::config::EconomyConfig;
use crate::hash::{hash_parts, Hash, RECEIPT_DOMAIN, RECIPIENT_DOMAIN, RELAY_KEY_DOMAIN};
use crate::merkle::merkle_root;

/// Commitment a sender records so only the intended recipient can consent to a payout.
///
/// The chain never sees the recipient's key: it stores this hash, and a receipt presents the key.
/// Without it any bonded relay could sign for an envelope it merely knows the hash of, and be paid
/// out of a stranger's escrow.
#[must_use]
pub fn recipient_commitment(recipient_key: &[u8; 32]) -> Hash {
    hash_parts(&[&[RECIPIENT_DOMAIN], recipient_key])
}

/// The receipt key a relay must use in `epoch`: `BLAKE3(0x05 ‖ relay ‖ epoch)`.
///
/// Binding the key to the relay's account makes a receipt non-transferable: a copied receipt is
/// useless to anyone but the relay whose account derives the key.
#[must_use]
pub fn relay_epoch_key(relay: &[u8], epoch: u32) -> Hash {
    hash_parts(&[&[RELAY_KEY_DOMAIN], relay, &epoch.to_le_bytes()])
}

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
pub fn retrieval_receipt_leaf(
    envelope_id: &Hash,
    bytes: u64,
    epoch: u32,
    days: u32,
    custodian: &[u8],
) -> Hash {
    hash_parts(&[
        &[RECEIPT_DOMAIN],
        b"custody",
        envelope_id,
        &bytes.to_le_bytes(),
        &epoch.to_le_bytes(),
        &days.to_le_bytes(),
        custodian,
    ])
}

/// The root a batch of receipts is submitted under.
#[must_use]
pub fn receipt_root(leaves: &[Hash]) -> Hash {
    merkle_root(leaves)
}

/// Number of epochs the submission window spans, derived from the configured epoch length.
///
/// Both are durations in seconds divided by `epoch_secs` rather than by a day: the epoch is the
/// cross-module clock (`B14`), and a twelve-hour epoch must not shorten the 72-hour window.
#[must_use]
pub const fn window_epochs(cfg: &EconomyConfig) -> u32 {
    div_ceil(cfg.receipt_window_secs, cfg.epoch_secs)
}

/// Epochs after which an unsubmitted receipt is void and the escrow refunds instead.
#[must_use]
pub const fn void_epochs(cfg: &EconomyConfig) -> u32 {
    div_ceil(cfg.receipt_void_secs, cfg.epoch_secs)
}

const fn div_ceil(value: u64, divisor: u64) -> u32 {
    if divisor == 0 {
        return 0;
    }
    let quotient = value / divisor;
    if value.is_multiple_of(divisor) {
        quotient as u32
    } else {
        quotient as u32 + 1
    }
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
    fn a_relay_key_is_bound_to_the_relay_and_the_epoch() {
        let a = relay_epoch_key(b"relay-a", 7);
        assert_ne!(a, relay_epoch_key(b"relay-b", 7));
        assert_ne!(a, relay_epoch_key(b"relay-a", 8));
        assert_ne!(
            recipient_commitment(&[9u8; 32]),
            recipient_commitment(&[10u8; 32])
        );
    }

    #[test]
    fn a_shorter_epoch_keeps_the_window_at_seventy_two_hours() {
        let mut economy = cfg();
        economy.epoch_secs = 12 * 3_600;
        assert_eq!(window_epochs(&economy), 6);
        economy.epoch_secs = 172_800;
        assert_eq!(window_epochs(&economy), 2);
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
        assert_ne!(base, retrieval_receipt_leaf(&envelope, 1024, 7, 1, b"a"));
        assert_ne!(
            retrieval_receipt_leaf(&envelope, 1024, 7, 1, b"a"),
            retrieval_receipt_leaf(&envelope, 1024, 7, 2, b"a")
        );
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
