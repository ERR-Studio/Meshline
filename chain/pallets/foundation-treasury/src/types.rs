// SPDX-License-Identifier: GPL-3.0-or-later
//! Records the treasury pallet keeps.

use meshline_chain_primitives::{Hash, PurposeTag};

/// Which body may release funds, and how many approvals it needs.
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
pub enum Control {
    /// Genesis to month 12: the foundation multisig (3-of-5 by default).
    Multisig,
    /// Month 12 onwards: the elected council (4-of-7 by default).
    Council,
}

impl Control {
    /// The bodies in force at `month` (1-based), per ADR-0003 §5.
    #[must_use]
    pub const fn at(month: u32, council_month: u32) -> Self {
        if month >= council_month {
            Self::Council
        } else {
            Self::Multisig
        }
    }
}

/// Where a spend proposal is in its life.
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
pub enum ProposalState {
    /// Collecting approvals, inside its public lock window.
    Pending,
    /// Paid out.
    Executed,
    /// Stopped by a signer's objection.
    Vetoed,
}

/// One treasury outflow, waiting for approvals and then for its lock to expire.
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
pub struct SpendProposal<AccountId> {
    /// Who would receive the funds.
    pub beneficiary: AccountId,
    /// Nano to pay.
    pub amount: u128,
    /// Why, from the closed whitelist.
    pub purpose: PurposeTag,
    /// Root of the verified work that justifies the spend, checkable by any full node.
    pub evidence: Hash,
    /// Seconds since the Unix epoch when it was opened.
    pub created_at: u64,
    /// When the required approval count was first reached; the public lock starts here.
    pub approved_at: Option<u64>,
    /// Approvals recorded so far, the proposer's included.
    pub approvals: u32,
    /// Where it stands.
    pub state: ProposalState,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_switches_at_the_ratified_month() {
        assert_eq!(Control::at(1, 12), Control::Multisig);
        assert_eq!(Control::at(11, 12), Control::Multisig);
        assert_eq!(Control::at(12, 12), Control::Council);
        assert_eq!(Control::at(48, 12), Control::Council);
    }
}
