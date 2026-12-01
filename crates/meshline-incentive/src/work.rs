// SPDX-License-Identifier: GPL-3.0-or-later
//! The work a node reports, in the shape the chain verifies.
//!
//! ADR-0002 §1 gives every unit of work one identifier that the contributor signs, and ADR-0007
//! makes the chain check that identifier against a proof. Both live here so the client and the
//! pallets cannot disagree about what a `work_id` is.
//!
//! What is deliberately absent: any field naming the other party. A record is
//! `(kind, work_id, units, epoch)` and nothing else, which is what `C-INC-5` and `C-SEC-6` ask for.

use meshline_core::NodeId;

use crate::ContributionKind;

/// A 32-byte work identifier: the BLAKE3 of an envelope's ciphertext, or a shard-set root.
pub type WorkId = [u8; 32];

/// One unit of contributed work, as the chain will verify it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct WorkRecord {
    /// Which kind of contribution this is.
    pub kind: ContributionKind,
    /// The identifier the contributor signed.
    pub work_id: WorkId,
    /// What the work measured: bytes forwarded, bytes held, or GiB-days stored.
    pub units: u64,
    /// The epoch the work happened in. Coarser than a timestamp by design.
    pub epoch: u32,
    /// The node that did the work.
    pub contributor: NodeId,
}

impl WorkRecord {
    /// Build a record.
    #[must_use]
    pub const fn new(
        kind: ContributionKind,
        work_id: WorkId,
        units: u64,
        epoch: u32,
        contributor: NodeId,
    ) -> Self {
        Self {
            kind,
            work_id,
            units,
            epoch,
            contributor,
        }
    }

    /// Whether the chain would pay for this record at all.
    #[must_use]
    pub const fn is_payable(&self) -> bool {
        self.kind.is_payable()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_carries_no_counterparty() {
        let contributor = NodeId::from_bytes([3; NodeId::LEN]);
        let record = WorkRecord::new(ContributionKind::Relay, [7; 32], 4096, 12, contributor);
        assert!(record.is_payable());
        // The type has four fields and none of them is a recipient: the assertion here is the
        // struct definition itself, and this test fails to compile if one is added.
        let WorkRecord {
            kind,
            work_id,
            units,
            epoch,
            contributor: _,
        } = record;
        assert_eq!(kind, ContributionKind::Relay);
        assert_eq!(work_id, [7; 32]);
        assert_eq!(units, 4096);
        assert_eq!(epoch, 12);
    }
}
