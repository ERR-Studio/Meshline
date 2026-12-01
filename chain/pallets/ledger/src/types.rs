// SPDX-License-Identifier: GPL-3.0-or-later
//! Records the ledger pallet keeps on chain.
//!
//! Every type here is deliberately graph-free: an escrow knows who paid, a custody rental knows
//! which shard set it covers, and a tombstone knows a content hash. None of them carries a
//! sender/recipient pair, a timestamp finer than an epoch, or a hop route (`C-INC-5`, `C-SEC-6`).

use meshline_chain_primitives::Hash;

/// Identifier of one message escrow.
pub type EscrowId = u64;

/// Funds a sender pre-paid for one envelope, released against signed receipts.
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
pub struct Escrow<AccountId> {
    /// The payer. Needed for refunds and for the same-identity rule; never published per-receipt.
    pub payer: AccountId,
    /// Commitment to the recipient key that may authorise a payout from this escrow (ADR-0007 §3).
    ///
    /// Without it, any bonded relay could sign for an envelope it merely knows the hash of.
    pub recipient: Hash,
    /// Ciphertext bytes of the envelope, for pro-rata relay accounting.
    pub bytes: u64,
    /// Hop budget the sender paid for.
    pub hops_max: u8,
    /// Seconds since the Unix epoch when the escrow opened.
    pub opened_at: u64,
    /// What is left for relay payouts, in nano.
    pub relay_budget: u128,
    /// What is left for custody payouts, in nano.
    pub custody_budget: u128,
    /// Escrowed above the two budgets to keep the escrow account above the existential deposit.
    ///
    /// It is the sender's money and nothing ever pays it out, so the refund returns it too.
    pub floor: u128,
    /// Closed once both budgets and the floor are gone, or the escrow was refunded.
    pub closed: bool,
}

impl<AccountId> Escrow<AccountId> {
    /// Nothing left for either kind of provider and no floor to return.
    ///
    /// The floor is part of this because a closed escrow can no longer be refunded
    /// (`settle_refund` refuses one), so closing on the budgets alone would strand it.
    #[must_use]
    pub const fn is_spent(&self) -> bool {
        self.relay_budget == 0 && self.custody_budget == 0 && self.floor == 0
    }
}

/// A granted activation fee quota (ADR-0002 §4 rule 4).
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
pub struct Quota {
    /// What was granted.
    pub granted: u128,
    /// What is left to spend.
    pub remaining: u128,
    /// When the remainder lapses, in seconds since the Unix epoch.
    pub expires_at: u64,
}

/// Storage rent a writer pre-paid for one shard set.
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
pub struct StorageRent<AccountId> {
    /// The writer who paid the rent.
    pub writer: AccountId,
    /// Total rent deposited, in nano, for the whole committed period.
    pub deposited: u128,
    /// Rent already claimed by the provider, in nano.
    pub claimed: u128,
    /// Days the rent covers.
    pub days: u32,
    /// Days already claimed.
    pub days_claimed: u32,
}

impl<AccountId> StorageRent<AccountId> {
    /// Rent for one more day, spread evenly over the committed period.
    #[must_use]
    pub const fn per_day(&self) -> u128 {
        if self.days == 0 {
            0
        } else {
            self.deposited / self.days as u128
        }
    }

    /// Whether every committed day has been paid out.
    #[must_use]
    pub const fn is_exhausted(&self) -> bool {
        self.days_claimed >= self.days
    }
}

/// The on-chain trace a soft delete leaves: a content hash and the epoch it was hidden in.
///
/// This is what `C-MSG-4` asks for — the local hide is invisible to the chain, the trace is not —
/// and it is also all the chain is allowed to know.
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
pub struct Tombstone {
    /// Monotonic sequence number, so two tombstones in one epoch still order.
    pub seq: u64,
    /// The epoch the deletion happened in.
    pub epoch: u32,
}

/// What a settlement call achieved, for a caller that wants to log or test the amount.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Settlement {
    /// Nano released from the escrow.
    pub paid: u128,
    /// Nano left unclaimed in the escrow because of the single-source cap.
    pub withheld: u128,
}

/// Key of a content-addressed envelope: `BLAKE3(ciphertext)`.
pub type EnvelopeId = Hash;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rent_per_day_never_divides_by_zero() {
        let rent = StorageRent {
            writer: 1u8,
            deposited: 700,
            claimed: 0,
            days: 0,
            days_claimed: 0,
        };
        assert_eq!(rent.per_day(), 0);
        let rent = StorageRent {
            writer: 1u8,
            deposited: 700,
            claimed: 0,
            days: 7,
            days_claimed: 0,
        };
        assert_eq!(rent.per_day(), 100);
        assert!(!rent.is_exhausted());
    }

    #[test]
    fn an_escrow_is_spent_only_when_both_budgets_are_gone() {
        let mut escrow = Escrow {
            payer: 1u8,
            recipient: [0u8; 32],
            bytes: 0,
            hops_max: 1,
            opened_at: 0,
            relay_budget: 5,
            custody_budget: 0,
            floor: 0,
            closed: false,
        };
        assert!(!escrow.is_spent());
        escrow.relay_budget = 0;
        assert!(escrow.is_spent());
    }
}
