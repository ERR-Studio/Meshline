// SPDX-License-Identifier: GPL-3.0-or-later
//! Chain stand-ins for tests: one that accepts and remembers, one that is never reachable.

use crate::{
    ChainReceipt, IncentiveError, PendingReceipt, WorkRecord,
    submit::{ReceiptSubmitter, WorkSubmitter},
};

#[cfg(test)]
use crate::{receipt::ReceiptQueue, submit::flush};

/// A chain stand-in that accepts everything and remembers what it was given.
#[derive(Clone, Debug, Default)]
pub struct InMemoryChain {
    received: Vec<PendingReceipt>,
    work: Vec<WorkRecord>,
    height: u64,
}

impl InMemoryChain {
    /// A fresh in-memory chain.
    #[must_use]
    pub fn new() -> Self {
        Self {
            received: Vec::new(),
            work: Vec::new(),
            height: 1,
        }
    }

    /// Everything the chain accepted, in submission order.
    #[must_use]
    pub fn received(&self) -> &[PendingReceipt] {
        &self.received
    }

    /// Work records the chain accepted.
    #[must_use]
    pub fn work(&self) -> &[WorkRecord] {
        &self.work
    }

    /// The height it reports for each accepted call.
    #[must_use]
    pub const fn height(&self) -> u64 {
        self.height
    }
}

impl ReceiptSubmitter for InMemoryChain {
    fn submit(&mut self, batch: &[PendingReceipt]) -> Result<ChainReceipt, IncentiveError> {
        self.received.extend_from_slice(batch);
        self.height += 1;
        Ok(ChainReceipt {
            height: self.height,
        })
    }
}

impl WorkSubmitter for InMemoryChain {
    fn submit_work(&mut self, record: &WorkRecord) -> Result<ChainReceipt, IncentiveError> {
        self.work.push(*record);
        self.height += 1;
        Ok(ChainReceipt {
            height: self.height,
        })
    }
}

/// A chain stand-in that is never reachable, for testing the offline path.
#[derive(Clone, Copy, Debug, Default)]
pub struct OfflineChain;

impl ReceiptSubmitter for OfflineChain {
    fn submit(&mut self, _batch: &[PendingReceipt]) -> Result<ChainReceipt, IncentiveError> {
        Err(IncentiveError::Rejected {
            reason: "chain unreachable",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: u64 = 3_600;

    fn receipt(recorded_at: u64) -> PendingReceipt {
        PendingReceipt {
            work_id: [2; 32],
            bytes: 512,
            epoch: 1,
            recorded_at,
            signature: [0; 64],
        }
    }

    #[test]
    fn a_flush_submits_everything_live() {
        let mut queue = ReceiptQueue::new(72 * HOUR);
        queue.enqueue(receipt(0), 0).expect("fresh");
        queue.enqueue(receipt(HOUR), HOUR).expect("fresh");
        let mut chain = InMemoryChain::new();
        let outcome = flush(&mut queue, &mut chain, HOUR).expect("accepted");
        assert_eq!(outcome.accepted, 2);
        assert_eq!(chain.received().len(), 2);
        assert!(queue.is_empty());
    }

    #[test]
    fn a_failed_flush_keeps_the_queue() {
        let mut queue = ReceiptQueue::new(72 * HOUR);
        queue.enqueue(receipt(0), 0).expect("fresh");
        let mut chain = OfflineChain;
        assert!(flush(&mut queue, &mut chain, HOUR).is_err());
        assert_eq!(queue.len(), 1);
    }

    #[test]
    fn an_expired_receipt_is_not_submitted() {
        let mut queue = ReceiptQueue::new(72 * HOUR);
        queue.enqueue(receipt(0), 0).expect("fresh");
        let mut chain = InMemoryChain::new();
        let outcome = flush(&mut queue, &mut chain, 100 * HOUR).expect("nothing to do");
        assert_eq!(outcome.accepted, 0);
        assert_eq!(outcome.expired, 1);
        assert!(chain.received().is_empty());
    }

    #[test]
    fn work_records_reach_the_chain() {
        let mut chain = InMemoryChain::new();
        let record = WorkRecord::new(
            crate::ContributionKind::Storage,
            [4; 32],
            1_000,
            9,
            meshline_core::NodeId::from_bytes([1; meshline_core::NodeId::LEN]),
        );
        assert!(chain.submit_work(&record).is_ok());
        assert_eq!(chain.work(), &[record]);
    }
}
