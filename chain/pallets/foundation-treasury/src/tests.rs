// SPDX-License-Identifier: GPL-3.0-or-later
//! Treasury control: the premine, approvals, the lock, the cap and the purpose whitelist.

use frame_support::{assert_noop, assert_ok};
use meshline_chain_primitives::{PurposeTag, NANO_PER_COIN};

use crate::{
    mock::*,
    types::{Control, ProposalState},
    Approvals, CouncilActive, Error, Pallet, Proposals, ReleasedThisWindow, Signers,
};

const COIN: u128 = NANO_PER_COIN;

fn propose(beneficiary: u64, amount: u128, purpose: PurposeTag) -> u32 {
    let before = crate::NextProposalId::<Test>::get();
    assert_ok!(crate::Pallet::<Test>::open_proposal(
        &1,
        beneficiary,
        amount,
        purpose,
        [7u8; 32]
    ));
    assert!(crate::NextProposalId::<Test>::get() > before);
    before
}

#[test]
fn genesis_mints_the_whole_supply_into_the_two_pots() {
    new_test_ext().execute_with(|| {
        let policy = meshline_chain_primitives::TreasuryConfig::ratified();
        assert_eq!(Pallet::<Test>::balance(), policy.premine());
        assert_eq!(
            crate::mock::Balances::free_balance(8_888),
            policy.reward_pool()
        );
        assert_eq!(
            crate::mock::Balances::total_issuance(),
            policy.total_supply,
            "genesis must mint exactly the fixed supply and nothing more"
        );
        assert_eq!(Signers::<Test>::get().len(), 5);
    });
}

#[test]
fn only_a_signer_may_open_a_proposal() {
    new_test_ext().execute_with(|| {
        assert_noop!(
            crate::Pallet::<Test>::open_proposal(&9, 10, COIN, PurposeTag::Audit, [0u8; 32]),
            Error::<Test>::NotASigner
        );
    });
}

#[test]
fn a_spend_above_the_monthly_allowance_is_refused() {
    new_test_ext().execute_with(|| {
        // Month 1 releases 5,000,000 Coin of a 300,000,000 premine; 6,000,000 is too much.
        assert_noop!(
            crate::Pallet::<Test>::open_proposal(
                &1,
                10,
                6_000_000 * COIN,
                PurposeTag::RelaySubsidy,
                [0u8; 32]
            ),
            Error::<Test>::ExceedsReleaseCap
        );
        assert!(crate::Pallet::<Test>::open_proposal(
            &1,
            10,
            5_000_000 * COIN,
            PurposeTag::RelaySubsidy,
            [0u8; 32]
        )
        .is_ok());
    });
}

#[test]
fn a_client_dev_grant_is_closed_until_the_stabilization_phase() {
    new_test_ext().execute_with(|| {
        assert_noop!(
            crate::Pallet::<Test>::open_proposal(&1, 10, COIN, PurposeTag::ClientDev, [0u8; 32]),
            Error::<Test>::PurposeNotAllowed
        );
    });
}

#[test]
fn an_executed_spend_needs_three_of_five_and_a_seven_day_lock() {
    new_test_ext().execute_with(|| {
        let id = propose(10, 1_000 * COIN, PurposeTag::Audit);
        assert_noop!(
            crate::Pallet::<Test>::execute(id),
            Error::<Test>::NotEnoughApprovals
        );
        assert_ok!(crate::Pallet::<Test>::approve(&2, id));
        assert_noop!(
            crate::Pallet::<Test>::execute(id),
            Error::<Test>::NotEnoughApprovals
        );
        assert_ok!(crate::Pallet::<Test>::approve(&3, id));
        assert_noop!(
            crate::Pallet::<Test>::execute(id),
            Error::<Test>::StillLocked
        );
        advance(7 * 86_400);
        let treasury_before = Pallet::<Test>::balance();
        assert_ok!(crate::Pallet::<Test>::execute(id));
        assert_eq!(crate::mock::Balances::free_balance(10), 1_000 * COIN);
        assert_eq!(treasury_before - Pallet::<Test>::balance(), 1_000 * COIN);
        assert_eq!(
            Proposals::<Test>::get(id).expect("exists").state,
            ProposalState::Executed
        );
        assert_eq!(ReleasedThisWindow::<Test>::get(), 1_000 * COIN);
    });
}

#[test]
fn a_proposal_cannot_execute_twice() {
    new_test_ext().execute_with(|| {
        let id = propose(10, 100 * COIN, PurposeTag::Audit);
        assert_ok!(crate::Pallet::<Test>::approve(&2, id));
        assert_ok!(crate::Pallet::<Test>::approve(&3, id));
        advance(7 * 86_400);
        assert_ok!(crate::Pallet::<Test>::execute(id));
        assert_noop!(
            crate::Pallet::<Test>::execute(id),
            Error::<Test>::ProposalClosed
        );
    });
}

#[test]
fn one_signer_cannot_approve_twice() {
    new_test_ext().execute_with(|| {
        let id = propose(10, 100 * COIN, PurposeTag::Audit);
        assert_noop!(
            crate::Pallet::<Test>::approve(&1, id),
            Error::<Test>::AlreadyApproved
        );
        assert_eq!(Approvals::<Test>::iter_prefix(id).count(), 1);
    });
}

#[test]
fn an_objection_stops_the_spend() {
    new_test_ext().execute_with(|| {
        let id = propose(10, 100 * COIN, PurposeTag::Audit);
        assert_ok!(crate::Pallet::<Test>::approve(&2, id));
        assert_ok!(crate::Pallet::<Test>::approve(&3, id));
        assert_ok!(crate::Pallet::<Test>::veto(&4, id));
        advance(7 * 86_400);
        assert_noop!(
            crate::Pallet::<Test>::execute(id),
            Error::<Test>::ProposalClosed
        );
    });
}

#[test]
fn control_moves_to_the_council_at_month_twelve() {
    new_test_ext().execute_with(|| {
        assert_eq!(Pallet::<Test>::current_control().0, Control::Multisig);
        assert_noop!(
            crate::Pallet::<Test>::transition(),
            Error::<Test>::TooEarlyForCouncil
        );
        advance(12 * MONTH_SECS);
        assert_eq!(Pallet::<Test>::month_now(), 13);
        assert_eq!(Pallet::<Test>::current_control(), (Control::Council, 4));
        assert_ok!(crate::Pallet::<Test>::transition());
        assert!(CouncilActive::<Test>::get());
        assert_noop!(
            crate::Pallet::<Test>::transition(),
            Error::<Test>::CouncilAlreadyActive
        );
    });
}

#[test]
fn the_window_resets_every_thirty_days() {
    new_test_ext().execute_with(|| {
        let id = propose(10, 100 * COIN, PurposeTag::Audit);
        assert_ok!(crate::Pallet::<Test>::approve(&2, id));
        assert_ok!(crate::Pallet::<Test>::approve(&3, id));
        advance(7 * 86_400);
        assert_ok!(crate::Pallet::<Test>::execute(id));
        assert_eq!(ReleasedThisWindow::<Test>::get(), 100 * COIN);
        advance(MONTH_SECS);
        Pallet::<Test>::roll_window();
        assert_eq!(ReleasedThisWindow::<Test>::get(), 0);
    });
}

#[test]
fn the_quota_pool_budget_is_a_share_of_the_window_release() {
    new_test_ext().execute_with(|| {
        use pallet_meshline_ledger::quota::QuotaBudget;
        // Nothing released yet this window, so the pool may redeem nothing.
        assert_eq!(Pallet::<Test>::quota_headroom(), 0);
        let id = propose(10, 5_000_000 * COIN, PurposeTag::RelaySubsidy);
        assert_ok!(Pallet::<Test>::approve(&2, id));
        assert_ok!(Pallet::<Test>::approve(&3, id));
        advance(7 * 86_400);
        assert_ok!(Pallet::<Test>::execute(id));
        // 0.5% of the 5M bootstrap release.
        assert_eq!(Pallet::<Test>::quota_headroom(), 25_000 * COIN);
        Pallet::<Test>::record_quota_redemption(10_000 * COIN);
        assert_eq!(Pallet::<Test>::quota_headroom(), 15_000 * COIN);
    });
}

#[test]
fn the_public_lock_starts_when_the_threshold_is_reached() {
    new_test_ext().execute_with(|| {
        let id = propose(10, 100 * COIN, PurposeTag::Audit);
        // Waiting before the last approval does not shorten the public review window.
        advance(7 * 86_400);
        assert_ok!(crate::Pallet::<Test>::approve(&2, id));
        assert_ok!(crate::Pallet::<Test>::approve(&3, id));
        assert_noop!(
            crate::Pallet::<Test>::execute(id),
            Error::<Test>::StillLocked
        );
        advance(7 * 86_400);
        assert_ok!(crate::Pallet::<Test>::execute(id));
    });
}

#[test]
fn a_new_window_resets_the_quota_redemption_counter() {
    new_test_ext().execute_with(|| {
        use pallet_meshline_ledger::quota::QuotaBudget;
        Pallet::<Test>::record_quota_redemption(1_000);
        assert_eq!(crate::QuotaRedeemedThisWindow::<Test>::get(), 1_000);
        advance(MONTH_SECS);
        Pallet::<Test>::roll_window();
        assert_eq!(crate::QuotaRedeemedThisWindow::<Test>::get(), 0);
    });
}

#[test]
fn a_new_month_rolls_the_allowance_before_judging_a_proposal() {
    new_test_ext().execute_with(|| {
        let id = propose(10, 5_000_000 * COIN, PurposeTag::RelaySubsidy);
        assert_ok!(crate::Pallet::<Test>::approve(&2, id));
        assert_ok!(crate::Pallet::<Test>::approve(&3, id));
        advance(7 * 86_400);
        assert_ok!(crate::Pallet::<Test>::execute(id));
        // Same window: nothing left.
        assert_noop!(
            crate::Pallet::<Test>::open_proposal(&1, 10, COIN, PurposeTag::Audit, [0u8; 32]),
            Error::<Test>::ExceedsReleaseCap
        );
        advance(MONTH_SECS);
        assert_ok!(crate::Pallet::<Test>::open_proposal(
            &1,
            10,
            COIN,
            PurposeTag::Audit,
            [0u8; 32]
        ));
    });
}

#[test]
fn the_budget_judges_the_window_it_is_actually_in() {
    new_test_ext().execute_with(|| {
        use pallet_meshline_ledger::quota::QuotaBudget;
        let id = propose(10, 5_000_000 * COIN, PurposeTag::RelaySubsidy);
        assert_ok!(Pallet::<Test>::approve(&2, id));
        assert_ok!(Pallet::<Test>::approve(&3, id));
        advance(7 * 86_400);
        assert_ok!(Pallet::<Test>::execute(id));
        assert_eq!(Pallet::<Test>::quota_headroom(), 25_000 * COIN);
        // Cross the boundary without anyone calling `roll_window` first: the budget rolls itself, so
        // last window's release cannot be spent again on top of the new window's.
        advance(MONTH_SECS);
        assert_eq!(Pallet::<Test>::quota_headroom(), 0);
        Pallet::<Test>::record_quota_redemption(1_000);
        assert_eq!(crate::QuotaRedeemedThisWindow::<Test>::get(), 1_000);
    });
}
