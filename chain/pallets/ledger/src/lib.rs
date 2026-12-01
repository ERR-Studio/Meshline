// SPDX-License-Identifier: GPL-3.0-or-later
//! # `pallet-meshline-ledger`
//!
//! The money side of the incentive chain: it charges a sender for a message or a storage write,
//! escrows what the providers will later earn, releases that escrow only against receipts that the
//! contribution pallet has verified, and keeps the soft-delete trace the spec requires.
//!
//! It owns no policy of its own. Every rate and window is read from [`EconomyConfig`], stored here
//! as a parameter set so governance can change it without a runtime upgrade (`C-INC-7`, `B8`).
//!
//! ## What this pallet may not store
//!
//! Nothing that could be reassembled into a communication graph. Escrows are keyed by the envelope
//! hash, tombstones by the content hash, and no record carries a sender/receiver pair; the payout
//! events name a provider and an amount, never a counterparty (`C-INC-5`, `C-SEC-6`).

#![cfg_attr(not(feature = "std"), no_std)]
// The `#[pallet::event]` macro generates a `Clone`-based accessor for every event field, which
// trips `clone_on_copy` on the `Copy` fields this chain uses (hashes, amounts, epochs).
#![allow(clippy::clone_on_copy)]

pub use pallet::*;
pub mod ops;
pub mod quota;
pub mod settlement;
pub mod types;
pub mod weights;

pub use types::{EnvelopeId, Escrow, EscrowId, Settlement, StorageRent, Tombstone};

#[cfg(feature = "runtime-benchmarks")]
mod benchmarks;
#[cfg(test)]
mod economics;
#[cfg(test)]
mod mock;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_quota;

#[frame_support::pallet]
pub mod pallet {
    use frame_support::{
        pallet_prelude::*,
        traits::{
            fungible::{Inspect, Mutate},
            tokens::Preservation,
            Get, Time,
        },
        PalletId,
    };
    use frame_system::pallet_prelude::*;
    use meshline_chain_primitives::{EconomyConfig, Hash};
    use sp_runtime::traits::AccountIdConversion;

    use crate::types::{EnvelopeId, Escrow, StorageRent, Tombstone};

    /// Configuration of the ledger pallet.
    #[pallet::config]
    pub trait Config: frame_system::Config {
        /// The native fungible balance, in nano. Pinned to `u128` so fee arithmetic is exact.
        type Currency: Mutate<Self::AccountId, Balance = u128>;

        /// Wall clock in milliseconds, supplied by the timestamp inherent.
        type Time: Time<Moment = u64>;

        /// Where escrowed funds sit between a payment and its settlement.
        type PalletId: Get<PalletId>;

        /// Where non-refundable message fees go: the contribution reward pool of ADR-0003.
        type FeeSink: Get<Self::AccountId>;

        /// The treasury's quota pool (ADR-0002 §4 rule 4): the account that backs activation quotas.
        type QuotaPool: Get<Self::AccountId>;

        /// What the pool may redeem this window. Only the treasury knows its own release schedule.
        type QuotaBudget: crate::quota::QuotaBudget;
    }

    #[pallet::pallet]
    pub struct Pallet<T>(_);

    /// The adjustable price list and every window the ledger enforces.
    #[pallet::storage]
    pub type Economy<T> = StorageValue<_, EconomyConfig, ValueQuery>;

    /// Open and closed message escrows, keyed by envelope hash.
    #[pallet::storage]
    pub type Messages<T: Config> =
        StorageMap<_, Blake2_128Concat, EnvelopeId, Escrow<T::AccountId>, OptionQuery>;

    /// Pre-paid storage rent, keyed by the shard-set root it covers.
    #[pallet::storage]
    pub type Rents<T: Config> =
        StorageMap<_, Blake2_128Concat, Hash, StorageRent<T::AccountId>, OptionQuery>;

    /// Soft-delete traces. The only thing the chain learns about a deletion.
    #[pallet::storage]
    pub type Tombstones<T> = StorageMap<_, Blake2_128Concat, Hash, Tombstone, OptionQuery>;

    /// Number of tombstones, so a trace has a monotonic sequence number.
    #[pallet::storage]
    pub type TombstoneCount<T> = StorageValue<_, u64, ValueQuery>;

    /// Activation fee quotas, one per activated identity (ADR-0002 §4 rule 4).
    #[pallet::storage]
    pub type Quotas<T: Config> =
        StorageMap<_, Blake2_128Concat, T::AccountId, crate::types::Quota, OptionQuery>;

    /// Nano the quota pool has paid out in total, for auditability.
    #[pallet::storage]
    pub type QuotaRedeemed<T> = StorageValue<_, u128, ValueQuery>;

    /// Relay income per `(epoch, provider)`, used by the single-source share cap.
    #[pallet::storage]
    pub type RelayAccrual<T: Config> =
        StorageMap<_, Twox64Concat, (u32, T::AccountId), u128, ValueQuery>;

    /// Income one payer has contributed to one relay in one epoch (ADR-0002 §4 rule 2).
    #[pallet::storage]
    pub type PayerAccrual<T: Config> =
        StorageMap<_, Twox64Concat, (u32, T::AccountId, T::AccountId), u128, ValueQuery>;

    #[pallet::event]
    #[pallet::generate_deposit(pub(super) fn deposit_event)]
    pub enum Event<T: Config> {
        /// A sender paid for one envelope and escrowed its hop and custody budgets.
        MessageCharged {
            /// Who paid.
            payer: T::AccountId,
            /// The envelope that was paid for.
            envelope: EnvelopeId,
            /// Non-refundable fee, in nano.
            fee: u128,
            /// Ciphertext bytes.
            bytes: u64,
            /// Refundable budget escrowed for providers, in nano.
            escrowed: u128,
        },
        /// A writer pre-paid rent for a shard set.
        StorageCharged {
            /// Who paid.
            payer: T::AccountId,
            /// Shard-set root the rent covers.
            shard_root: Hash,
            /// Rent deposited, in nano.
            rent: u128,
        },
        /// A relay was paid for forwarding ciphertext. No counterparty is named.
        RelayPaid {
            /// The provider that earned.
            provider: T::AccountId,
            /// Nano paid out.
            paid: u128,
            /// Nano the share cap kept in escrow.
            withheld: u128,
            /// The epoch the work belongs to.
            epoch: u32,
        },
        /// A custody provider was paid for holding an envelope.
        CustodyPaid {
            /// The provider that earned.
            provider: T::AccountId,
            /// Nano paid out.
            paid: u128,
        },
        /// A storage provider was paid one day of verified rent.
        StorageRentPaid {
            /// The provider that earned.
            provider: T::AccountId,
            /// Shard-set root the rent covers.
            shard_root: Hash,
            /// Nano paid out.
            paid: u128,
        },
        /// A soft delete left its on-chain trace.
        Tombstoned {
            /// Hash of the content the local side hid.
            content_hash: Hash,
            /// The epoch of the deletion.
            epoch: u32,
        },
        /// A new identity was granted a fee quota.
        QuotaGranted {
            /// Who holds it.
            who: T::AccountId,
            /// Nano granted.
            amount: u128,
            /// When the remainder lapses.
            expires_at: u64,
        },
        /// A quota paid part of a fee or a rent.
        QuotaSpent {
            /// Whose quota paid.
            who: T::AccountId,
            /// Nano the pool covered.
            amount: u128,
            /// Nano left in the quota.
            remaining: u128,
        },
        /// A lapsed quota was dropped; the unspent remainder never became money.
        QuotaExpired {
            /// Whose quota lapsed.
            who: T::AccountId,
            /// Nano that lapsed unspent.
            unspent: u128,
        },
        /// An unclaimed escrow returned to its payer.
        EscrowRefunded {
            /// Who got the money back.
            payer: T::AccountId,
            /// Nano returned.
            amount: u128,
        },
    }

    /// Failure modes of the ledger.
    #[pallet::error]
    pub enum Error<T> {
        /// The escrow is already spent or refunded.
        EscrowClosed,
        /// No escrow exists for that envelope.
        UnknownEnvelope,
        /// No rent record exists for that shard set.
        UnknownShardSet,
        /// A provider cannot be paid for work on its own envelope: that is self-farming.
        SelfPayment,
        /// Nothing was payable: the budget is gone or the receipt is outside its window.
        NothingToPay,
        /// The receipt is past the 72-hour window of ADR-0002 §5.
        ReceiptOutOfWindow,
        /// The receipt is older than the voidness horizon.
        ReceiptVoid,
        /// The escrow has not reached the refund horizon yet.
        NotExpired,
        /// The storage rent covers no days.
        EmptyRental,
        /// This content hash already has a tombstone.
        TombstoneExists,
        /// A payout was claimed with a key the sender did not authorise for that envelope.
        RecipientMismatch,
        /// Rent is already pre-paid for that shard set.
        RentalExists,
        /// An escrow already exists for that envelope.
        EnvelopeExists,
        /// The receipt claims more ciphertext bytes than the envelope was funded for.
        BytesExceedEnvelope,
        /// This identity already holds a quota; it is granted once.
        QuotaExists,
        /// A quota of zero would be pointless.
        ZeroQuota,
        /// No quota is recorded for that account.
        UnknownQuota,
        /// The quota has not lapsed yet.
        QuotaStillValid,
    }

    #[pallet::hooks]
    impl<T: Config> Hooks<BlockNumberFor<T>> for Pallet<T> {}

    #[pallet::genesis_config]
    pub struct GenesisConfig<T: Config> {
        /// The price list and windows the chain starts with.
        pub economy: EconomyConfig,
        #[serde(skip)]
        _phantom: core::marker::PhantomData<T>,
    }

    impl<T: Config> Default for GenesisConfig<T> {
        fn default() -> Self {
            Self {
                economy: EconomyConfig::ratified(),
                _phantom: core::marker::PhantomData,
            }
        }
    }

    #[pallet::genesis_build]
    impl<T: Config> BuildGenesisConfig for GenesisConfig<T> {
        fn build(&self) {
            Economy::<T>::put(self.economy);
        }
    }

    #[pallet::call]
    impl<T: Config> Pallet<T> {
        /// Pay for one envelope and escrow the hop and custody budgets its providers will claim.
        ///
        /// `ciphertext_len` is the envelope's ciphertext size; the chain never sees the plaintext
        /// or the parties. The non-refundable part goes to the reward pool, the rest is released
        /// only against receipts verified by the contribution pallet.
        #[pallet::call_index(0)]
        #[pallet::weight(crate::weights::send_message())]
        pub fn send_message(
            origin: OriginFor<T>,
            envelope: EnvelopeId,
            recipient: Hash,
            ciphertext_len: u32,
            hops_max: u8,
            custody_days_max: u32,
        ) -> DispatchResult {
            let payer = ensure_signed(origin)?;
            Self::charge_message(
                &payer,
                envelope,
                recipient,
                ciphertext_len,
                hops_max,
                custody_days_max,
            )
        }

        /// Pre-pay rent for a shard set the sender is having stored.
        #[pallet::call_index(1)]
        #[pallet::weight(crate::weights::record_storage_write())]
        pub fn record_storage_write(
            origin: OriginFor<T>,
            shard_root: Hash,
            bytes: u64,
            days: u32,
        ) -> DispatchResult {
            let payer = ensure_signed(origin)?;
            Self::charge_storage(&payer, shard_root, bytes, days)
        }

        /// Leave the on-chain trace of a local soft delete.
        ///
        /// This records that the caller hid content it holds. It does not recall, erase, or ask
        /// anyone else to delete anything (`C-MSG-4`).
        #[pallet::call_index(2)]
        #[pallet::weight(crate::weights::register_tombstone())]
        pub fn register_tombstone(origin: OriginFor<T>, content_hash: Hash) -> DispatchResult {
            let who = ensure_signed(origin)?;
            Self::trace_deletion(&who, content_hash)
        }

        /// Return whatever a stale escrow still holds to its payer.
        ///
        /// Permissionless: anyone may call it after the escrow TTL, and the money always goes to the
        /// payer recorded in the escrow, never to the caller.
        #[pallet::call_index(3)]
        #[pallet::weight(crate::weights::refund_escrow())]
        pub fn refund_escrow(origin: OriginFor<T>, envelope: EnvelopeId) -> DispatchResult {
            ensure_signed(origin)?;
            Self::settle_refund(&envelope)
        }

        /// Drop a lapsed activation quota, so storage does not keep dead rows.
        ///
        /// Permissionless and moneyless: the unspent remainder was never a balance and simply lapses.
        #[pallet::call_index(4)]
        #[pallet::weight(crate::weights::expire_quota())]
        pub fn expire_quota(origin: OriginFor<T>, who: T::AccountId) -> DispatchResult {
            ensure_signed(origin)?;
            Self::drop_lapsed_quota(&who)
        }
    }

    impl<T: Config> Pallet<T> {
        /// Current settlement epoch, derived from the chain clock.
        #[must_use]
        pub fn epoch() -> u32 {
            let now = T::Time::now() / 1_000;
            (now / Economy::<T>::get().epoch_secs) as u32
        }

        /// The account that holds escrowed funds. Derived from the pallet id, never stored, so it
        /// cannot drift from the id the runtime configured.
        #[must_use]
        pub fn escrow_account() -> T::AccountId {
            let account: T::AccountId = T::PalletId::get().into_account_truncating();
            account
        }

        /// Free balance of `who`, in nano.
        #[must_use]
        pub fn balance_of(who: &T::AccountId) -> u128 {
            <T::Currency as Inspect<T::AccountId>>::balance(who)
        }

        /// Move `amount` from `from` to `to`, refusing to close an account it would leave empty.
        pub(crate) fn transfer_between(
            from: &T::AccountId,
            to: &T::AccountId,
            amount: u128,
        ) -> DispatchResult {
            <T::Currency as Mutate<T::AccountId>>::transfer(
                from,
                to,
                amount,
                Preservation::Expendable,
            )
            .map(|_| ())
        }

        /// Now, in seconds since the Unix epoch.
        #[must_use]
        pub fn now_secs() -> u64 {
            T::Time::now() / 1_000
        }
    }
}
