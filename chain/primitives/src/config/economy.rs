// SPDX-License-Identifier: GPL-3.0-or-later
//! The economic policy of the chain, as data.
//!
//! `C-INC-7` / `B8` forbid burying a rate, threshold or cycle in logic, so every number below is a
//! field of [`EconomyConfig`], stored on chain and adjustable through governance. The defaults are
//! the ones ratified in ADR-0002 §2; the pallets never read a literal.
//!
//! Units are integer `nano` (1 Coin = 1e9 nano), matching ADR-0002 §1. No floating point appears
//! anywhere in the chain.

/// Nano units in one Coin (ADR-0002 §1: nine decimals, smallest unit `nano`).
pub const NANO_PER_COIN: u128 = 1_000_000_000;
/// Bytes in one KiB, used by the message fee.
pub const BYTES_PER_KIB: u128 = 1024;
/// Bytes in one MiB, used by the relay rate.
pub const BYTES_PER_MIB: u128 = 1024 * 1024;
/// Bytes in one GiB, used by the storage rate.
pub const BYTES_PER_GIB: u128 = 1024 * 1024 * 1024;
/// Seconds in a day; the epoch length and every day-denominated rate derive from it.
pub const SECONDS_PER_DAY: u64 = 86_400;

/// Every adjustable economic parameter of the incentive chain.
///
/// One type, one storage item per pallet that needs it, one place to change a rate. Amounts are in
/// nano; durations are in seconds unless the field says otherwise.
#[derive(
    serde::Serialize,
    serde::Deserialize,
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
pub struct EconomyConfig {
    /// Fixed fee charged for every envelope, regardless of size (ADR-0002: 0.0001 Coin).
    pub msg_base_fee: u128,
    /// Fee per byte of ciphertext (ADR-0002: 10 nano).
    pub msg_byte_fee: u128,
    /// Relay fee per MiB of ciphertext forwarded (ADR-0002: 0.001 Coin).
    pub relay_rate: u128,
    /// Custody fee per envelope per day while the recipient is offline (ADR-0002: 0.00002 Coin).
    pub custody_rate: u128,
    /// Storage fee per GiB per day (ADR-0002: 0.01 Coin).
    pub storage_rate: u128,
    /// Bond per concurrent relay circuit slot (ADR-0002: 10 Coin).
    pub bond_relay_slot: u128,
    /// Bond per declared GiB of storage capacity (ADR-0002: 1 Coin).
    pub bond_storage_gib: u128,
    /// Bond a new identity must lock to become eligible for the activation quota (ADR-0002: 1 Coin).
    pub bond_activation: u128,
    /// Fee quota granted to a new identity (ADR-0002 §4 rule 4: 0.5 Coin).
    ///
    /// It is a quota, not a balance: it pays the holder's own message fees and storage rent, flows
    /// from the treasury's quota pool straight to the operators, cannot be transferred, and lapses.
    ///
    /// **Property:** a quota can only ever pay a fee sink or a rent escrow, never anything
    /// refundable. That is why the message escrow is outside it even though the escrow is part of the
    /// cost of sending: escrow returns to the sender, so pool-funded escrow would be a redemption
    /// path for a quota that is meant never to be held. Any new charge type has to keep this shape.
    pub activation_quota: u128,
    /// How long the activation bond stays locked (ADR-0002 §4 rule 4: 90 days).
    pub activation_lock_secs: u64,
    /// How long a granted quota stays spendable before the remainder lapses (ADR-0002: 90 days).
    pub quota_validity_secs: u64,
    /// Length of a settlement epoch in seconds (ADR-0002 §6: one day).
    pub epoch_secs: u64,
    /// Window in which a signed offline receipt must reach the chain (ADR-0002 §5: 72 hours).
    pub receipt_window_secs: u64,
    /// Age at which an unsubmitted settlement receipt is void (ADR-0002 §5: 30 days).
    pub receipt_void_secs: u64,
    /// Cooldown between scheduling an unbond and withdrawing the bond (ADR-0002: 14 days).
    pub unbond_cooldown_secs: u64,
    /// Lifetime of an unclaimed message escrow before the remainder returns to the payer
    /// (ADR-0002 §3: 7 days).
    pub escrow_ttl_secs: u64,
    /// Smallest amount an escrow holds. Keeps the escrow account above the existential deposit so a
    /// tiny message can still create it; the floor is refundable like any other unclaimed budget.
    pub min_escrow: u128,
    /// Share of one relay's epoch income a single payer may fund, in basis points
    /// (ADR-0002 §4 rule 2: 20%). Above the floor below, the excess is carried to a later claim.
    pub single_source_share_bp: u32,
    /// Epoch income below which the single-source rule is not applied.
    ///
    /// ADR-0002 §4 rule 2 read strictly says one payer may fund at most `single_source_share_bp` of
    /// a relay's income, which makes a relay with a single customer earn nothing at all and locks
    /// the carry forward. The floor keeps small and new relays alive: the anti-concentration rule
    /// binds once a relay is earning real money, not while it has one customer.
    pub relay_cap_floor: u128,
}

impl Default for EconomyConfig {
    fn default() -> Self {
        Self::ratified()
    }
}

impl EconomyConfig {
    /// The ratified defaults. Every value here is daisy-chained from `NANO_PER_COIN` so a reader
    /// can check it against ADR-0002 §2 without a calculator.
    #[must_use]
    pub const fn ratified() -> Self {
        Self {
            msg_base_fee: NANO_PER_COIN / 10_000,
            msg_byte_fee: 10,
            relay_rate: NANO_PER_COIN / 1_000,
            custody_rate: NANO_PER_COIN / 50_000,
            storage_rate: NANO_PER_COIN / 100,
            bond_relay_slot: 10 * NANO_PER_COIN,
            bond_storage_gib: NANO_PER_COIN,
            bond_activation: NANO_PER_COIN,
            activation_quota: NANO_PER_COIN / 2,
            activation_lock_secs: 90 * SECONDS_PER_DAY,
            quota_validity_secs: 90 * SECONDS_PER_DAY,
            epoch_secs: SECONDS_PER_DAY,
            receipt_window_secs: 72 * 3_600,
            receipt_void_secs: 30 * SECONDS_PER_DAY,
            unbond_cooldown_secs: 14 * SECONDS_PER_DAY,
            escrow_ttl_secs: 7 * SECONDS_PER_DAY,
            min_escrow: 1_000,
            single_source_share_bp: 2_000,
            relay_cap_floor: 1_000 * NANO_PER_COIN,
        }
    }

    /// Fee for one envelope: the flat part plus the per-byte part, rounded up so that no single
    /// byte is free.
    #[must_use]
    pub const fn message_fee(&self, ciphertext_len: u32) -> u128 {
        self.msg_base_fee + self.msg_byte_fee * ciphertext_len as u128
    }

    /// Relay fee for `bytes` of forwarded ciphertext, rounded up to the next nano.
    #[must_use]
    pub const fn relay_fee(&self, bytes: u64) -> u128 {
        div_ceil(self.relay_rate * bytes as u128, BYTES_PER_MIB)
    }

    /// Custody fee for holding one envelope for `days` days.
    #[must_use]
    pub const fn custody_fee(&self, days: u32) -> u128 {
        self.custody_rate * days as u128
    }

    /// Storage rent for `bytes` held for `days` days, rounded up to the next nano.
    #[must_use]
    pub const fn storage_rent(&self, bytes: u64, days: u32) -> u128 {
        div_ceil(
            self.storage_rate * bytes as u128 * days as u128,
            BYTES_PER_GIB,
        )
    }

    /// Bond required to run `slots` concurrent relay circuits.
    #[must_use]
    pub const fn relay_bond(&self, slots: u32) -> u128 {
        self.bond_relay_slot * slots as u128
    }

    /// Bond required to declare `gib` GiB of storage capacity.
    #[must_use]
    pub const fn storage_bond(&self, gib: u32) -> u128 {
        self.bond_storage_gib * gib as u128
    }

    /// Length of one epoch in blocks, given the block time in milliseconds.
    #[must_use]
    pub const fn epoch_blocks(&self, block_time_millis: u64) -> u64 {
        self.epoch_secs / (block_time_millis / 1_000)
    }
}

/// Ceiling division that cannot overflow, used so a fractional nano still charges one nano.
const fn div_ceil(numerator: u128, denominator: u128) -> u128 {
    if denominator == 0 {
        return 0;
    }
    let quotient = numerator / denominator;
    if numerator.is_multiple_of(denominator) {
        quotient
    } else {
        quotient + 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_one_kib_message_costs_about_0_00011_coin() {
        let fee = EconomyConfig::ratified().message_fee(1024);
        assert_eq!(fee, 100_000 + 10 * 1024);
        assert_eq!(fee, 110_240);
    }

    #[test]
    fn relay_is_dearer_than_storage_per_byte() {
        let cfg = EconomyConfig::ratified();
        let relay_one_mib = cfg.relay_fee(BYTES_PER_MIB as u64);
        let storage_one_mib_month = cfg.storage_rent(BYTES_PER_MIB as u64, 30);
        assert_eq!(relay_one_mib, NANO_PER_COIN / 1_000);
        assert!(relay_one_mib > storage_one_mib_month);
    }

    #[test]
    fn custody_is_cheaper_than_relay_per_byte() {
        let cfg = EconomyConfig::ratified();
        assert_eq!(cfg.custody_fee(1), NANO_PER_COIN / 50_000);
        assert!(cfg.custody_fee(1) < cfg.relay_fee(1_048_576));
    }

    #[test]
    fn rent_never_rounds_a_charge_down_to_zero() {
        let cfg = EconomyConfig::ratified();
        assert_eq!(cfg.storage_rent(1, 1), 1);
        assert_eq!(cfg.relay_fee(1), 1);
        assert_eq!(cfg.storage_rent(0, 1), 0);
    }

    #[test]
    fn bonds_follow_the_declared_capacity() {
        let cfg = EconomyConfig::ratified();
        assert_eq!(cfg.relay_bond(3), 30 * NANO_PER_COIN);
        assert_eq!(cfg.storage_bond(4), 4 * NANO_PER_COIN);
    }
}
