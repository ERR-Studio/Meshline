// SPDX-License-Identifier: GPL-3.0-or-later
//! # `pallet-foundation-treasury`
//!
//! The genesis premine, the dual release curve, and the body that authorises an outflow.
//!
//! Issuance happens exactly once, at genesis, from a single enum variant (`C-ISS-1`, `C-INC-8`):
//! the fixed supply is split into the foundation treasury and the contribution reward pool. Nothing
//! after that mints. Treasury money leaves only through an approved `SpendProposal` inside the
//! month's schedule and the 2%-of-genesis window cap of ADR-0003 §3.
//!
//! The curve itself is a pure function in [`meshline_chain_primitives::treasury`]; this pallet only
//! counts months, approvals and windows around it.

#![cfg_attr(not(feature = "std"), no_std)]
// The `#[pallet::event]` macro generates a `Clone`-based accessor for every event field, which
// trips `clone_on_copy` on the `Copy` fields this chain uses (hashes, amounts, epochs).
#![allow(clippy::clone_on_copy)]

extern crate alloc;

pub use pallet::*;
pub mod control;
pub mod release;
pub mod types;
pub mod weights;

pub use types::{Control, ProposalState, SpendProposal};

/// The quota pool's monthly budget, which only the treasury can compute (ADR-0002 §4 rule 4).
///
/// The pool may pay out at most `quota_pool_bp` of what the treasury released in the same 30-day
/// window. That keeps every quota redemption inside the release curve instead of beside it, and it
/// is a cap on redemptions rather than on funding, so the pool cannot be drained faster than the
/// treasury earns the right to back it.
impl<T: Config> pallet_meshline_ledger::quota::QuotaBudget for Pallet<T> {
    fn quota_headroom() -> u128 {
        // Roll first: without it a redemption made just after the boundary would still be judged
        // against last window's release and last window's counter, so one actual month could spend
        // the previous window's headroom and then the new window's as well.
        Self::roll_window();
        let policy = Policy::<T>::get();
        let cap = ReleasedThisWindow::<T>::get() * u128::from(policy.quota_pool_bp) / 10_000;
        cap.saturating_sub(QuotaRedeemedThisWindow::<T>::get())
    }

    fn record_quota_redemption(amount: u128) {
        // No roll here on purpose: the ledger asks `quota_headroom` immediately before it records, so
        // the window is already the current one and a second roll would only add writes to the
        // weighed path.
        QuotaRedeemedThisWindow::<T>::mutate(|paid| *paid = paid.saturating_add(amount));
    }
}

#[cfg(test)]
mod mock;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_release;

#[frame_support::pallet]
pub mod pallet {
    use frame_support::{
        pallet_prelude::*,
        traits::{fungible::Mutate, Get, Time},
        BoundedVec, PalletId,
    };
    use frame_system::pallet_prelude::*;
    use meshline_chain_primitives::{Hash, PurposeTag, TreasuryConfig};
    use sp_runtime::traits::AccountIdConversion;

    use crate::types::SpendProposal;

    /// Maximum signers the control body may have (7 seats plus room for the genesis five).
    pub const MAX_SIGNERS: u32 = 16;

    /// Configuration of the treasury pallet.
    #[pallet::config]
    pub trait Config: frame_system::Config {
        /// The native fungible balance, pinned to `u128` like the rest of the chain.
        type Currency: Mutate<Self::AccountId, Balance = u128>;

        /// Wall clock in milliseconds.
        type Time: Time<Moment = u64>;

        /// Derives the treasury's own account.
        type PalletId: Get<PalletId>;

        /// Account that receives the contribution reward share of the supply.
        type RewardPool: Get<Self::AccountId>;
    }

    #[pallet::pallet]
    pub struct Pallet<T>(_);

    /// The release policy: supply, premine, phases, cap, control transition.
    #[pallet::storage]
    pub type Policy<T> = StorageValue<_, TreasuryConfig, ValueQuery>;

    /// When the chain's month counter started, in seconds.
    #[pallet::storage]
    pub type GenesisAt<T> = StorageValue<_, u64, ValueQuery>;

    /// Start of the current 30-day outflow window, in seconds.
    #[pallet::storage]
    pub type WindowStart<T> = StorageValue<_, u64, ValueQuery>;

    /// Nano released inside the current window.
    #[pallet::storage]
    pub type ReleasedThisWindow<T> = StorageValue<_, u128, ValueQuery>;

    /// Nano released since genesis.
    #[pallet::storage]
    pub type ReleasedTotal<T> = StorageValue<_, u128, ValueQuery>;

    /// Nano the quota pool has redeemed in this 30-day window (ADR-0002 §4 rule 4).
    #[pallet::storage]
    pub type QuotaRedeemedThisWindow<T> = StorageValue<_, u128, ValueQuery>;

    /// Nano standing as bond guarantees, which do not consume circulating supply.
    #[pallet::storage]
    pub type Guarantees<T> = StorageValue<_, u128, ValueQuery>;

    /// The signers allowed to approve a spend.
    #[pallet::storage]
    pub type Signers<T: Config> =
        StorageValue<_, BoundedVec<T::AccountId, ConstU32<MAX_SIGNERS>>, ValueQuery>;

    /// Approvals a spend needs while the multisig is in force.
    #[pallet::storage]
    pub type Threshold<T> = StorageValue<_, u32, ValueQuery>;

    /// Whether the council handoff has happened.
    #[pallet::storage]
    pub type CouncilActive<T> = StorageValue<_, bool, ValueQuery>;

    /// Open, executed and vetoed spend proposals.
    #[pallet::storage]
    pub type Proposals<T: Config> =
        StorageMap<_, Twox64Concat, u32, SpendProposal<T::AccountId>, OptionQuery>;

    /// Which signers have approved which proposal.
    #[pallet::storage]
    pub type Approvals<T: Config> =
        StorageDoubleMap<_, Twox64Concat, u32, Blake2_128Concat, T::AccountId, (), OptionQuery>;

    /// Id the next proposal will get.
    #[pallet::storage]
    pub type NextProposalId<T> = StorageValue<_, u32, ValueQuery>;

    #[pallet::event]
    #[pallet::generate_deposit(pub(super) fn deposit_event)]
    pub enum Event<T: Config> {
        /// The premine and the reward pool were minted at genesis.
        Minted {
            /// Nano pre-mined into the treasury.
            premine: u128,
            /// Nano minted into the contribution reward pool.
            reward_pool: u128,
        },
        /// A signer opened a spend proposal.
        Proposed {
            /// Proposal id.
            id: u32,
            /// Nano requested.
            amount: u128,
            /// Why the money is needed.
            purpose: PurposeTag,
        },
        /// A signer approved a proposal.
        Approved {
            /// Proposal id.
            id: u32,
            /// Approvals recorded so far.
            approvals: u32,
        },
        /// A proposal paid out.
        Executed {
            /// Proposal id.
            id: u32,
            /// Who received it.
            beneficiary: T::AccountId,
            /// Nano paid.
            amount: u128,
        },
        /// A signer stopped a proposal.
        Vetoed {
            /// Proposal id.
            id: u32,
        },
        /// Control moved from the multisig to the council.
        ControlTransferred {
            /// Seats on the council.
            seats: u32,
        },
    }

    /// Failure modes of the treasury.
    #[pallet::error]
    pub enum Error<T> {
        /// A spend of zero is meaningless and cannot be counted against the cap.
        ZeroAmount,
        /// The schedule or the monthly cap does not cover this spend.
        ExceedsReleaseCap,
        /// The purpose is not funded in this phase.
        PurposeNotAllowed,
        /// The caller is not one of the treasury's signers.
        NotASigner,
        /// No such proposal.
        UnknownProposal,
        /// The proposal already executed or was vetoed.
        ProposalClosed,
        /// This signer already approved it.
        AlreadyApproved,
        /// Not enough approvals for the body in force.
        NotEnoughApprovals,
        /// The public lock window has not expired yet.
        StillLocked,
        /// The treasury balance cannot cover the payout.
        TreasuryEmpty,
        /// The council handoff is not due yet.
        TooEarlyForCouncil,
        /// The council is already in control.
        CouncilAlreadyActive,
        /// Genesis minted a supply that does not match the policy.
        SupplyMismatch,
    }

    #[pallet::hooks]
    impl<T: Config> Hooks<BlockNumberFor<T>> for Pallet<T> {}

    #[pallet::genesis_config]
    pub struct GenesisConfig<T: Config> {
        /// The release policy and the supply split.
        pub policy: TreasuryConfig,
        /// The genesis foundation signers.
        pub signers: alloc::vec::Vec<T::AccountId>,
        /// The multisig threshold at genesis.
        pub threshold: u32,
        /// Chain start in seconds since the Unix epoch; the month counter counts from here.
        pub started_at: u64,
        #[serde(skip)]
        _phantom: core::marker::PhantomData<T>,
    }

    impl<T: Config> Default for GenesisConfig<T> {
        fn default() -> Self {
            let policy = TreasuryConfig::ratified();
            Self {
                policy,
                signers: alloc::vec::Vec::new(),
                threshold: policy.genesis_threshold,
                started_at: 0,
                _phantom: core::marker::PhantomData,
            }
        }
    }

    #[pallet::genesis_build]
    impl<T: Config> BuildGenesisConfig for GenesisConfig<T> {
        fn build(&self) {
            let premine = self.policy.premine();
            let reward_pool = self.policy.reward_pool();
            let treasury = T::PalletId::get().into_account_truncating();
            <T::Currency as Mutate<T::AccountId>>::mint_into(&treasury, premine)
                .expect("genesis mint of the premine cannot fail on an empty chain");
            <T::Currency as Mutate<T::AccountId>>::mint_into(&T::RewardPool::get(), reward_pool)
                .expect("genesis mint of the reward pool cannot fail on an empty chain");
            Policy::<T>::put(self.policy);
            GenesisAt::<T>::put(self.started_at);
            WindowStart::<T>::put(self.started_at);
            Threshold::<T>::put(self.threshold);
            let signers = BoundedVec::try_from(self.signers.clone())
                .expect("genesis signer list is bounded by MAX_SIGNERS");
            Signers::<T>::put(signers);
            Pallet::<T>::deposit_event(Event::Minted {
                premine,
                reward_pool,
            });
        }
    }

    #[pallet::call]
    impl<T: Config> Pallet<T> {
        /// Open a spend proposal. The proposer's approval counts as the first.
        #[pallet::call_index(0)]
        #[pallet::weight(crate::weights::propose())]
        pub fn propose_spend(
            origin: OriginFor<T>,
            beneficiary: T::AccountId,
            amount: u128,
            purpose: PurposeTag,
            evidence: Hash,
        ) -> DispatchResult {
            let who = ensure_signed(origin)?;
            Self::open_proposal(&who, beneficiary, amount, purpose, evidence)
        }

        /// Approve a pending proposal.
        #[pallet::call_index(1)]
        #[pallet::weight(crate::weights::approve())]
        pub fn approve_spend(origin: OriginFor<T>, id: u32) -> DispatchResult {
            let who = ensure_signed(origin)?;
            Self::approve(&who, id)
        }

        /// Pay a proposal that has enough approvals and whose lock has expired.
        #[pallet::call_index(2)]
        #[pallet::weight(crate::weights::execute())]
        pub fn execute_spend(origin: OriginFor<T>, id: u32) -> DispatchResult {
            ensure_signed(origin)?;
            Self::execute(id)
        }

        /// Stop a pending proposal. Any signer may object.
        #[pallet::call_index(3)]
        #[pallet::weight(crate::weights::approve())]
        pub fn veto_spend(origin: OriginFor<T>, id: u32) -> DispatchResult {
            let who = ensure_signed(origin)?;
            Self::veto(&who, id)
        }

        /// Move control from the multisig to the council once month 12 has begun.
        #[pallet::call_index(4)]
        #[pallet::weight(crate::weights::approve())]
        pub fn transition_control(origin: OriginFor<T>) -> DispatchResult {
            ensure_signed(origin)?;
            Self::transition()
        }
    }

    impl<T: Config> Pallet<T> {
        /// The treasury's own account, derived from the pallet id.
        #[must_use]
        pub fn account() -> T::AccountId {
            T::PalletId::get().into_account_truncating()
        }

        /// Now, in seconds since the Unix epoch.
        #[must_use]
        pub fn now_secs() -> u64 {
            T::Time::now() / 1_000
        }

        /// Free balance of the treasury, in nano.
        #[must_use]
        pub fn balance() -> u128 {
            <T::Currency as frame_support::traits::fungible::Inspect<T::AccountId>>::balance(
                &Self::account(),
            )
        }
    }
}
