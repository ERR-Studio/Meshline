// SPDX-License-Identifier: GPL-3.0-or-later
//! # `pallet-contribution`
//!
//! Proof-of-contribution, not proof-of-work (`C-INC-4`). The chain verifies three things and pays
//! for none of them on trust:
//!
//! - **Storage and custody**: a Merkle-PDP challenge per epoch, seeded from the epoch's block hash,
//!   so any full node can recompute which chunks were asked for and check the answer for free
//!   (ADR-0007 §2).
//! - **Relay**: recipient-signed delivery receipts, batched under a Merkle root (ADR-0007 §3).
//! - **Capacity**: a bonded account per slot or per GiB, which is the sybil gate of ADR-0002 §4.
//!
//! Nothing here stores a sender/recipient pair. Receipts carry a one-time key, anchors carry a
//! writer key and a shard root, and the epoch appears without a finer timestamp (`C-INC-5`,
//! `C-SEC-6`).

#![cfg_attr(not(feature = "std"), no_std)]
// The `#[pallet::event]` macro generates a `Clone`-based accessor for every event field, which
// trips `clone_on_copy` on the `Copy` fields this chain uses (hashes, amounts, epochs).
#![allow(clippy::clone_on_copy)]

extern crate alloc;

pub use pallet::*;
pub mod bonds;
pub mod emission;
pub mod proof;
pub mod receipts;
pub mod types;
pub mod verifier;
pub mod weights;

pub use types::{
    Bond, DatasetCommitment, ReceiptBatchRecord, RelayReceipt, RetrievalReceipt, ShardAnchor,
    ShardProof,
};

// The quota's own trait lives with the ledger, which is the only thing that can grant or spend one
// (ADR-0002 §4 rule 4). This pallet only decides eligibility; see `pallet_meshline_ledger::quota`.

#[cfg(test)]
mod mock;
#[cfg(test)]
mod tests_bonds;
#[cfg(test)]
mod tests_emission;
#[cfg(test)]
mod tests_proof;
#[cfg(test)]
mod tests_receipts;

#[frame_support::pallet]
pub mod pallet {
    use frame_support::{
        pallet_prelude::*,
        traits::{
            fungible::{Mutate, MutateHold},
            Get, Time,
        },
        BoundedVec,
    };
    use frame_system::pallet_prelude::*;
    use meshline_chain_primitives::{ContributionRules, EconomyConfig, EconomyProvider, Hash};
    use pallet_meshline_ledger::settlement::EscrowSettlement;

    use pallet_meshline_ledger::quota::QuotaGranter;

    use crate::types::{
        Bond, DatasetCommitment, ReceiptBatchRecord, RelayReceipt, ShardAnchor, ShardProof,
        MAX_ABSENCES, MAX_PROVIDERS, MAX_RECEIPTS, MAX_SHARDS,
    };

    /// Configuration of the contribution pallet.
    #[pallet::config]
    pub trait Config: frame_system::Config {
        /// The native fungible balance, pinned to `u128` like the ledger's.
        type Currency: Mutate<Self::AccountId, Balance = u128>
            + MutateHold<Self::AccountId, Balance = u128, Reason = Self::RuntimeHoldReason>;

        /// Wall clock in milliseconds.
        type Time: Time<Moment = u64>;

        /// Live price list, owned by the ledger.
        type Economy: EconomyProvider;

        /// The only seam that can move escrowed money.
        type Ledger: EscrowSettlement<Self::AccountId>;

        /// Account that receives slashed bonds (the foundation treasury).
        type TreasuryAccount: Get<Self::AccountId>;

        /// The 700M contribution reward pool this pallet pays out of (ADR-0003 §2).
        type RewardPool: Get<Self::AccountId>;

        /// Where the block producers' 15% of each epoch's emission goes.
        type ValidatorPool: Get<Self::AccountId>;

        /// Where the one-time activation fee quota is granted from (ADR-0002 §4 rule 4).
        type Quota: QuotaGranter<Self::AccountId>;

        /// Why a bond is held.
        type RuntimeHoldReason: From<HoldReason>;
    }

    #[pallet::pallet]
    pub struct Pallet<T>(_);

    /// Reasons funds are held by this pallet.
    #[pallet::composite_enum]
    pub enum HoldReason {
        /// A bond backing relay capacity, storage capacity, or activation.
        #[codec(index = 0)]
        ContributionBond,
    }

    /// Verification and staking rules. Adjustable by governance, never by code.
    #[pallet::storage]
    pub type Rules<T> = StorageValue<_, ContributionRules, ValueQuery>;

    /// What each account has bonded.
    #[pallet::storage]
    pub type Bonds<T: Config> = StorageMap<_, Blake2_128Concat, T::AccountId, Bond, ValueQuery>;

    /// When an unbond may be withdrawn, in seconds.
    #[pallet::storage]
    pub type UnbondAt<T: Config> = StorageMap<_, Blake2_128Concat, T::AccountId, u64, OptionQuery>;

    /// Writer-signed shard handoffs, keyed by provider and index in its dataset.
    #[pallet::storage]
    pub type Anchors<T: Config> = StorageDoubleMap<
        _,
        Blake2_128Concat,
        T::AccountId,
        Twox64Concat,
        u32,
        ShardAnchor,
        OptionQuery,
    >;

    /// Each provider's dataset commitment for the epoch it made it.
    #[pallet::storage]
    pub type Datasets<T: Config> =
        StorageMap<_, Blake2_128Concat, T::AccountId, DatasetCommitment, OptionQuery>;

    /// The last epoch a provider answered its challenge in. `None` means it never answered.
    #[pallet::storage]
    pub type LastProof<T: Config> = StorageMap<_, Blake2_128Concat, T::AccountId, u32, OptionQuery>;

    /// Recent absences per provider, pruned to the longest ladder window.
    #[pallet::storage]
    pub type Absences<T: Config> = StorageMap<
        _,
        Blake2_128Concat,
        T::AccountId,
        BoundedVec<u32, ConstU32<MAX_ABSENCES>>,
        ValueQuery,
    >;

    /// The chain-authenticated seed for the current epoch's challenge, written at epoch close.
    ///
    /// Providers used to supply this value; that let one reuse a seed it had answers for. Here it is
    /// the hash of a block the provider did not author, so the sample set is unpredictable.
    #[pallet::storage]
    pub type ChallengeSeed<T> = StorageValue<_, <T as frame_system::Config>::Hash, OptionQuery>;

    /// Accounts permanently marked as having claimed the one-time activation quota.
    #[pallet::storage]
    pub type Activated<T: Config> = StorageMap<_, Blake2_128Concat, T::AccountId, (), OptionQuery>;

    /// What each receipt leaf has been paid so far, so a cap-withheld remainder stays claimable.
    #[pallet::storage]
    pub type ReceiptClaims<T> = StorageMap<_, Blake2_128Concat, Hash, u128, ValueQuery>;

    /// Ciphertext bytes a relay settled receipts for in one epoch.
    ///
    /// This is the only measure of relay work the chain has, and it is what the reward weights: a
    /// single receipt buys nothing, because a share is earned by moving bytes.
    #[pallet::storage]
    pub type RelayBytes<T: Config> =
        StorageMap<_, Twox64Concat, (u32, T::AccountId), u64, ValueQuery>;

    /// Number of batches a relay has submitted in an epoch, so roots are never overwritten.
    #[pallet::storage]
    pub type BatchCount<T: Config> =
        StorageMap<_, Twox64Concat, (u32, T::AccountId), u32, ValueQuery>;

    /// Every bonded account that may earn the pool share, kept apart from the audited list on
    /// purpose: a relay-only operator has storage nothing to prove, so it must never join the
    /// absence sweep (C-INC-1, C-INC-3).
    #[pallet::storage]
    pub type RewardProviders<T: Config> =
        StorageValue<_, BoundedVec<T::AccountId, ConstU32<MAX_PROVIDERS>>, ValueQuery>;

    /// Every bonded provider, so the epoch close can find who did not answer.
    #[pallet::storage]
    pub type Providers<T: Config> =
        StorageValue<_, BoundedVec<T::AccountId, ConstU32<MAX_PROVIDERS>>, ValueQuery>;

    /// Receipt batch roots, so anyone can prove a receipt was included.
    #[pallet::storage]
    pub type ReceiptBatches<T: Config> =
        StorageMap<_, Twox64Concat, (u32, T::AccountId, u32), ReceiptBatchRecord, OptionQuery>;

    /// Custody receipts already paid. A retrieval receipt is public once it is in a transaction, so
    /// without this any account could replay one and drain the sender's custody budget.
    #[pallet::storage]
    pub type CustodyClaims<T> = StorageMap<_, Blake2_128Concat, Hash, (), OptionQuery>;

    /// Receipt leaves already settled, which makes replay a no-op instead of a double payment.
    #[pallet::storage]
    pub type UsedReceipts<T> = StorageMap<_, Blake2_128Concat, Hash, (), OptionQuery>;

    /// Capacity revoked by the long penalty rung.
    #[pallet::storage]
    pub type Revoked<T: Config> = StorageMap<_, Blake2_128Concat, T::AccountId, (), OptionQuery>;

    /// The emission curve and its distribution rules (ADR-0003 §2).
    #[pallet::storage]
    pub type Emission<T> = StorageValue<_, meshline_chain_primitives::EmissionConfig, ValueQuery>;

    /// Nano the pool has paid out of the emission curve so far.
    #[pallet::storage]
    pub type Emitted<T> = StorageValue<_, u128, ValueQuery>;

    /// Reward that waited out `max_carry_epochs` and was returned to the pool (ADR-0003 §2).
    ///
    /// It is not lost and not paid to validators: payouts are capped by the pool balance, so the
    /// later tiers' emission pays it out of the same account. The counter exists so the fold is
    /// visible rather than implied.
    #[pallet::storage]
    pub type FoldedRemainder<T> = StorageValue<_, u128, ValueQuery>;

    /// Operator reward the last epochs could not allocate: `(amount, first epoch it was left over)`.
    ///
    /// The age is what bounds the carry; re-stamping it every epoch would let old money live forever.
    #[pallet::storage]
    pub type EmissionCarry<T> = StorageValue<_, (u128, u32), ValueQuery>;

    /// Emission epoch counter, kept apart from the challenge epoch so a gap in blocks cannot skip a
    /// decay tier.
    #[pallet::storage]
    pub type EmissionEpoch<T> = StorageValue<_, u32, ValueQuery>;

    /// When an operator first bonded, in seconds; eligibility counts `min_service_days` from here.
    #[pallet::storage]
    pub type InServiceAt<T: Config> =
        StorageMap<_, Blake2_128Concat, T::AccountId, u64, OptionQuery>;

    /// The epoch the chain believes it is in; advanced by the epoch-close hook.
    #[pallet::storage]
    pub type CurrentEpoch<T> = StorageValue<_, u32, ValueQuery>;

    #[pallet::event]
    #[pallet::generate_deposit(pub(super) fn deposit_event)]
    pub enum Event<T: Config> {
        /// An account bonded capacity.
        Bonded {
            /// Who bonded.
            who: T::AccountId,
            /// Relay slots added.
            relay_slots: u32,
            /// Storage GiB added.
            storage_gib: u32,
            /// Total held, in nano.
            amount: u128,
        },
        /// An account scheduled its unbond.
        UnbondScheduled {
            /// Who is unbonding.
            who: T::AccountId,
            /// Earliest withdrawal time, in seconds.
            at: u64,
        },
        /// An unbond was withdrawn.
        Unbonded {
            /// Who withdrew.
            who: T::AccountId,
            /// Nano released.
            amount: u128,
        },
        /// A new identity posted its activation bond and received its fee quota.
        Activated {
            /// Who activated.
            who: T::AccountId,
            /// Nano paid from the treasury.
            quota: u128,
        },
        /// A writer anchored a shard with a provider.
        ShardAnchored {
            /// The provider that will hold it.
            provider: T::AccountId,
            /// Its index in the provider's dataset.
            index: u32,
            /// Chunks in the shard.
            chunks: u32,
        },
        /// A provider acknowledged a shard.
        ShardConfirmed {
            /// The provider.
            provider: T::AccountId,
            /// The shard index.
            index: u32,
        },
        /// A provider committed its dataset root.
        DatasetCommitted {
            /// The provider.
            provider: T::AccountId,
            /// Shards covered.
            shards: u32,
            /// Chunks per shard.
            chunks: u32,
        },
        /// A challenge was answered correctly.
        ProofAccepted {
            /// The provider.
            provider: T::AccountId,
            /// The epoch answered.
            epoch: u32,
        },
        /// A provider missed its challenge.
        AbsenceRecorded {
            /// The provider.
            provider: T::AccountId,
            /// The epoch missed.
            epoch: u32,
        },
        /// The reward list was full, so this account earns nothing until a slot frees up.
        RewardListFull {
            /// Who missed the list.
            who: T::AccountId,
        },
        /// A provider was slashed.
        Slashed {
            /// The provider.
            provider: T::AccountId,
            /// Nano taken from the bond.
            amount: u128,
            /// Whether its capacity was revoked as well.
            revoked: bool,
        },
        /// A receipt batch was verified and settled.
        ReceiptBatchSettled {
            /// The relay that submitted it.
            relay: T::AccountId,
            /// The epoch the work belongs to.
            epoch: u32,
            /// Which batch of that epoch this is.
            batch: u32,
            /// Root over the verified leaves.
            root: Hash,
            /// Receipts settled.
            count: u32,
            /// Ciphertext bytes claimed.
            bytes: u64,
            /// Nano paid out.
            paid: u128,
        },
        /// The share cap withheld part of a relay payout; it is carried for its next claim.
        ReceiptWithheld {
            /// The relay that will be paid later.
            relay: T::AccountId,
            /// Nano withheld this time.
            withheld: u128,
            /// The epoch the work belongs to.
            epoch: u32,
        },
        /// A verified proof could not be paid for, which is not the provider's fault.
        ///
        /// Proof acceptance and rent payment are separate: an exhausted or missing rental must not
        /// turn an honest answer into an absence.
        RentUnpaid {
            /// The provider.
            provider: T::AccountId,
            /// The shard set whose rent could not be paid.
            shard_root: Hash,
        },
        /// A receipt was shown to be part of a settled batch.
        ReceiptProven {
            /// The relay whose batch it belongs to.
            relay: T::AccountId,
            /// The epoch of the batch.
            epoch: u32,
        },
    }

    /// Failure modes of the contribution pallet.
    #[pallet::error]
    pub enum Error<T> {
        /// The bond is below the rate for the requested capacity.
        BondTooSmall,
        /// The account has nothing bonded.
        NotBonded,
        /// The unbond cooldown has not elapsed.
        UnbondTooEarly,
        /// There is nothing to withdraw.
        NothingToUnbond,
        /// The account already claimed its activation quota.
        AlreadyActivated,
        /// The writer's handoff signature does not check out.
        AnchorSignatureInvalid,
        /// That shard index has no anchor.
        ShardMissing,
        /// The provider has not confirmed the shard.
        ShardNotConfirmed,
        /// More shards than one call may carry.
        TooManyShards,
        /// The committed dataset does not match its anchors.
        DatasetMismatch,
        /// The proof does not cover every sampled position.
        ProofCountMismatch,
        /// A sampled chunk did not verify against the dataset root.
        ProofInvalid,
        /// The epoch is not the one the challenge seed is bound to.
        ChallengeEpochMismatch,
        /// The receipt is outside the 72-hour window.
        ReceiptWindowClosed,
        /// The receipt epoch is in the future.
        ReceiptFromTheFuture,
        /// A receipt in the batch was already settled.
        ReceiptAlreadyUsed,
        /// A receipt signature does not check out.
        ReceiptSignatureInvalid,
        /// The batch carries no receipts.
        EmptyBatch,
        /// The relay has no bonded slot.
        NoRelaySlot,
        /// Capacity was revoked by the long penalty rung.
        CapacityRevoked,
        /// The receipt names a relay key that does not belong to the submitting account.
        RelayKeyMismatch,
        /// The batch repeats a receipt, which would pay twice for one delivery.
        DuplicateReceipt,
        /// The provider has no dataset commitment.
        NoDataset,
        /// The quota could not be granted.
        QuotaUnavailable,
        /// The receipt is not part of that batch.
        ReceiptNotInBatch,
        /// Too many providers to sweep at epoch close.
        TooManyProviders,
        /// The challenge for this epoch was already answered; rent is paid once per epoch.
        AlreadyProved,
        /// The receipt names a custodian other than the submitting account.
        NotTheCustodian,
    }

    /// Receipt batches accepted in this pallet, keyed above; the type alias keeps the declaration
    /// readable.
    pub type ReceiptsOf = BoundedVec<RelayReceipt, ConstU32<MAX_RECEIPTS>>;
    /// Proofs passed to one challenge answer.
    pub type ProofsOf = BoundedVec<ShardProof, ConstU32<MAX_SHARDS>>;

    #[pallet::hooks]
    impl<T: Config> Hooks<BlockNumberFor<T>> for Pallet<T> {
        fn on_initialize(_now: BlockNumberFor<T>) -> Weight {
            Self::maybe_close_epoch()
        }
    }

    #[pallet::genesis_config]
    pub struct GenesisConfig<T: Config> {
        /// The rules the chain starts with.
        pub rules: ContributionRules,
        #[serde(skip)]
        _phantom: core::marker::PhantomData<T>,
    }

    impl<T: Config> Default for GenesisConfig<T> {
        fn default() -> Self {
            Self {
                rules: ContributionRules::ratified(),
                _phantom: core::marker::PhantomData,
            }
        }
    }

    #[pallet::genesis_build]
    impl<T: Config> BuildGenesisConfig for GenesisConfig<T> {
        fn build(&self) {
            Rules::<T>::put(self.rules);
        }
    }

    #[pallet::call]
    impl<T: Config> Pallet<T> {
        /// Bond for `slots` concurrent relay circuits.
        #[pallet::call_index(0)]
        #[pallet::weight(crate::weights::bond())]
        pub fn bond_relay(origin: OriginFor<T>, slots: u32) -> DispatchResult {
            let who = ensure_signed(origin)?;
            Self::add_relay_bond(&who, slots)
        }

        /// Bond for `gib` GiB of declared storage capacity.
        #[pallet::call_index(1)]
        #[pallet::weight(crate::weights::bond())]
        pub fn bond_storage(origin: OriginFor<T>, gib: u32) -> DispatchResult {
            let who = ensure_signed(origin)?;
            Self::add_storage_bond(&who, gib)
        }

        /// Post the activation bond and receive the one-time fee quota.
        #[pallet::call_index(2)]
        #[pallet::weight(crate::weights::bond())]
        pub fn claim_activation(origin: OriginFor<T>) -> DispatchResult {
            let who = ensure_signed(origin)?;
            Self::activate(&who)
        }

        /// Start the unbond cooldown for everything currently bonded.
        #[pallet::call_index(3)]
        #[pallet::weight(crate::weights::bond())]
        pub fn schedule_unbond(origin: OriginFor<T>) -> DispatchResult {
            let who = ensure_signed(origin)?;
            Self::begin_unbond(&who)
        }

        /// Release the bond once the cooldown has elapsed.
        #[pallet::call_index(4)]
        #[pallet::weight(crate::weights::bond())]
        pub fn withdraw_unbonded(origin: OriginFor<T>) -> DispatchResult {
            let who = ensure_signed(origin)?;
            Self::withdraw(&who)
        }

        /// Anchor a shard with a provider, signed by the writer that produced it.
        #[pallet::call_index(5)]
        #[pallet::weight(crate::weights::anchor())]
        pub fn anchor_shard(
            origin: OriginFor<T>,
            provider: T::AccountId,
            index: u32,
            root: Hash,
            chunks: u32,
            signer: crate::types::AnchorSigner,
            signature: [u8; 64],
        ) -> DispatchResult {
            ensure_signed(origin)?;
            Self::anchor(&provider, index, root, chunks, &signer, &signature)
        }

        /// Acknowledge receipt of an anchored shard.
        #[pallet::call_index(6)]
        #[pallet::weight(crate::weights::anchor())]
        pub fn confirm_shard(origin: OriginFor<T>, index: u32) -> DispatchResult {
            let provider = ensure_signed(origin)?;
            Self::confirm(&provider, index)
        }

        /// Commit the dataset root for the shards this provider holds.
        #[pallet::call_index(7)]
        #[pallet::weight(crate::weights::commit())]
        pub fn commit_dataset(origin: OriginFor<T>, shards: u32, chunks: u32) -> DispatchResult {
            let provider = ensure_signed(origin)?;
            Self::commit(&provider, shards, chunks)
        }

        /// Answer this epoch's storage challenge.
        #[pallet::call_index(8)]
        #[pallet::weight(crate::weights::proof())]
        pub fn submit_pdp_proof(
            origin: OriginFor<T>,
            epoch: u32,
            proofs: ProofsOf,
        ) -> DispatchResult {
            let provider = ensure_signed(origin)?;
            Self::verify_challenge(&provider, epoch, &proofs)
        }

        /// Claim custody pay for holding an envelope the recipient has since fetched.
        #[pallet::call_index(11)]
        #[pallet::weight(crate::weights::receipts())]
        pub fn claim_custody(
            origin: OriginFor<T>,
            receipt: crate::types::RetrievalReceipt<T::AccountId>,
        ) -> DispatchResult {
            let provider = ensure_signed(origin)?;
            Self::verify_custody_claim(&provider, &receipt)
        }

        /// Settle a batch of recipient-signed relay receipts.
        #[pallet::call_index(9)]
        #[pallet::weight(crate::weights::receipts())]
        pub fn submit_receipt_batch(
            origin: OriginFor<T>,
            epoch: u32,
            receipts: ReceiptsOf,
        ) -> DispatchResult {
            let relay = ensure_signed(origin)?;
            Self::settle_batch(&relay, epoch, receipts)
        }

        /// Show that one receipt is inside a settled batch, as an audit aid.
        #[pallet::call_index(10)]
        #[pallet::weight(crate::weights::anchor())]
        pub fn prove_receipt(
            origin: OriginFor<T>,
            relay: T::AccountId,
            epoch: u32,
            batch: u32,
            receipt: RelayReceipt,
            leaf_index: u32,
            path: crate::types::Path,
        ) -> DispatchResult {
            ensure_signed(origin)?;
            Self::prove_inclusion(&relay, epoch, batch, &receipt, leaf_index, &path)
        }
    }

    impl<T: Config> Pallet<T> {
        /// The price list in force.
        #[must_use]
        pub fn economy() -> EconomyConfig {
            T::Economy::economy()
        }

        /// The rules in force.
        #[must_use]
        pub fn rules() -> ContributionRules {
            Rules::<T>::get()
        }

        /// The chain's current epoch, derived from the clock and the epoch length.
        #[must_use]
        pub fn epoch_now() -> u32 {
            let secs = T::Time::now() / 1_000;
            (secs / Self::economy().epoch_secs) as u32
        }
    }
}
