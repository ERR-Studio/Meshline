// SPDX-License-Identifier: GPL-3.0-or-later
//! Approvals, the lock window, and the 3-of-5 to 4-of-7 transition.

use frame_support::{ensure, pallet_prelude::DispatchResult, traits::tokens::Preservation};
use meshline_chain_primitives::PurposeTag;

use crate::{
    types::{Control, ProposalState, SpendProposal},
    Approvals, Error, Event, NextProposalId, Pallet, Policy, Proposals, Signers, Threshold,
};

impl<T: crate::Config> Pallet<T> {
    /// The body in force right now, with its signer list and threshold.
    #[must_use]
    pub fn current_control() -> (Control, u32) {
        let policy = Policy::<T>::get();
        let control = Control::at(Self::month_now(), policy.council_month);
        let required = match control {
            Control::Multisig => Threshold::<T>::get(),
            Control::Council => policy.council_threshold,
        };
        (control, required)
    }

    /// Whether `who` may approve treasury spends.
    #[must_use]
    pub fn is_signer(who: &T::AccountId) -> bool {
        Signers::<T>::get().contains(who)
    }

    /// Open a spend proposal; the proposer's approval counts as the first.
    pub(crate) fn open_proposal(
        who: &T::AccountId,
        beneficiary: T::AccountId,
        amount: u128,
        purpose: PurposeTag,
        evidence: [u8; 32],
    ) -> DispatchResult {
        ensure!(Self::is_signer(who), Error::<T>::NotASigner);
        // Roll the window first: otherwise a new month is judged against last month's spent budget.
        Self::roll_window();
        let policy = Policy::<T>::get();
        Self::ensure_purpose(&policy, purpose)?;
        Self::ensure_within_allowance(amount)?;
        let id = NextProposalId::<T>::get();
        NextProposalId::<T>::put(id.wrapping_add(1));
        let (_, required) = Self::current_control();
        Proposals::<T>::insert(
            id,
            SpendProposal {
                beneficiary,
                amount,
                purpose,
                evidence,
                created_at: Self::now_secs(),
                // Set only when the threshold is first reached; the public lock starts there, so a
                // proposer cannot open early and collect approvals after the lock has run out.
                approved_at: (required <= 1).then(Self::now_secs),
                approvals: 1,
                state: ProposalState::Pending,
            },
        );
        Approvals::<T>::insert(id, who.clone(), ());
        Self::deposit_event(Event::Proposed {
            id,
            amount,
            purpose,
        });
        Ok(())
    }

    /// Add an approval to a pending proposal.
    pub(crate) fn approve(username: &T::AccountId, id: u32) -> DispatchResult {
        ensure!(Self::is_signer(username), Error::<T>::NotASigner);
        let mut proposal = Proposals::<T>::get(id).ok_or(Error::<T>::UnknownProposal)?;
        ensure!(
            proposal.state == ProposalState::Pending,
            Error::<T>::ProposalClosed
        );
        ensure!(
            !Approvals::<T>::contains_key(id, username),
            Error::<T>::AlreadyApproved
        );
        Approvals::<T>::insert(id, username.clone(), ());
        proposal.approvals = proposal.approvals.saturating_add(1);
        let (_, required) = Self::current_control();
        if proposal.approvals >= required {
            // The public lock starts when the spend first has enough approvals to be carried out,
            // so a proposer cannot bank approvals after the review window has already run.
            proposal.approved_at.get_or_insert(Self::now_secs());
        }
        let approvals = proposal.approvals;
        Proposals::<T>::insert(id, proposal);
        Self::deposit_event(Event::Approved { id, approvals });
        Ok(())
    }

    /// Pay an approved proposal once its lock has expired.
    pub(crate) fn execute(id: u32) -> DispatchResult {
        Self::roll_window();
        let policy = Policy::<T>::get();
        let mut proposal = Proposals::<T>::get(id).ok_or(Error::<T>::UnknownProposal)?;
        ensure!(
            proposal.state == ProposalState::Pending,
            Error::<T>::ProposalClosed
        );
        let (_, required) = Self::current_control();
        ensure!(
            proposal.approvals >= required,
            Error::<T>::NotEnoughApprovals
        );
        let approved_at = proposal.approved_at.ok_or(Error::<T>::NotEnoughApprovals)?;
        let unlock_at = approved_at.saturating_add(u64::from(policy.lock_days) * 86_400);
        ensure!(Self::now_secs() >= unlock_at, Error::<T>::StillLocked);
        Self::ensure_purpose(&policy, proposal.purpose)?;
        Self::ensure_within_allowance(proposal.amount)?;
        let account = Self::account();
        <T::Currency as frame_support::traits::fungible::Mutate<T::AccountId>>::transfer(
            &account,
            &proposal.beneficiary,
            proposal.amount,
            Preservation::Expendable,
        )
        .map_err(|_| Error::<T>::TreasuryEmpty)?;
        proposal.state = ProposalState::Executed;
        Proposals::<T>::insert(id, &proposal);
        Self::record_outflow(proposal.amount);
        Self::deposit_event(Event::Executed {
            id,
            beneficiary: proposal.beneficiary.clone(),
            amount: proposal.amount,
        });
        Ok(())
    }

    /// Stop a proposal before it executes; any signer may raise the objection.
    pub(crate) fn veto(who: &T::AccountId, id: u32) -> DispatchResult {
        ensure!(Self::is_signer(who), Error::<T>::NotASigner);
        let mut proposal = Proposals::<T>::get(id).ok_or(Error::<T>::UnknownProposal)?;
        ensure!(
            proposal.state == ProposalState::Pending,
            Error::<T>::ProposalClosed
        );
        proposal.state = ProposalState::Vetoed;
        Proposals::<T>::insert(id, proposal);
        Self::deposit_event(Event::Vetoed { id });
        Ok(())
    }

    /// Hand control from the multisig to the council once month 12 has arrived.
    ///
    /// Elections are out of scope for P6: the seat count and threshold change as ADR-0003 §5
    /// requires, while the signer roll stays whatever genesis recorded. Modelling the handoff as a
    /// call keeps the deadline visible on chain instead of hiding it in a future runtime upgrade.
    pub(crate) fn transition() -> DispatchResult {
        let policy = Policy::<T>::get();
        ensure!(
            Self::month_now() >= policy.council_month,
            Error::<T>::TooEarlyForCouncil
        );
        ensure!(
            !crate::CouncilActive::<T>::get(),
            Error::<T>::CouncilAlreadyActive
        );
        crate::CouncilActive::<T>::put(true);
        Self::deposit_event(Event::ControlTransferred {
            seats: policy.council_seats,
        });
        Ok(())
    }
}
