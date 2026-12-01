// SPDX-License-Identifier: GPL-3.0-or-later
//! The offline receipt queue and its 72-hour deadline.
//!
//! ADR-0002 §5 allows a node that cannot reach the chain to accumulate receipts and submit them
//! later, but only inside a window: a receipt that misses it is void and the sender's escrow
//! refunds instead. The queue below is where that rule is enforced on the client, because the chain
//! can only reject a late receipt — it cannot know one was dropped.

use crate::{IncentiveError, work::WorkId};

/// A receipt waiting for a chain connection.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PendingReceipt {
    /// The envelope the receipt is about.
    pub work_id: WorkId,
    /// Ciphertext bytes actually forwarded.
    pub bytes: u64,
    /// The epoch the delivery happened in.
    pub epoch: u32,
    /// Local clock when this node learned about it, in seconds since the Unix epoch.
    pub recorded_at: u64,
    /// The recipient's signature over the receipt digest.
    pub signature: [u8; 64],
}

impl PendingReceipt {
    /// Deadline after which the chain will refuse the receipt.
    #[must_use]
    pub const fn deadline(&self, window_secs: u64) -> u64 {
        self.recorded_at + window_secs
    }

    /// Whether the receipt is still submittable at `now`.
    #[must_use]
    pub const fn is_live(&self, now: u64, window_secs: u64) -> bool {
        now <= self.deadline(window_secs)
    }
}

/// Receipts held while the node is offline.
#[derive(Clone, Debug)]
pub struct ReceiptQueue {
    window_secs: u64,
    entries: Vec<PendingReceipt>,
    expired: u64,
}

impl ReceiptQueue {
    /// A queue that voids a receipt `window_secs` after it was recorded.
    #[must_use]
    pub fn new(window_secs: u64) -> Self {
        Self {
            window_secs,
            entries: Vec::new(),
            expired: 0,
        }
    }

    /// Queue a receipt, refusing one that has already missed its window.
    ///
    /// # Errors
    ///
    /// Returns [`IncentiveError::ReceiptWindowClosed`] when `now` is past the deadline.
    pub fn enqueue(&mut self, receipt: PendingReceipt, now: u64) -> Result<(), IncentiveError> {
        if !receipt.is_live(now, self.window_secs) {
            self.expired += 1;
            return Err(IncentiveError::ReceiptWindowClosed);
        }
        self.entries.push(receipt);
        Ok(())
    }

    /// Drop every receipt whose window has closed, returning how many were dropped.
    pub fn prune(&mut self, now: u64) -> usize {
        let before = self.entries.len();
        self.entries
            .retain(|receipt| receipt.is_live(now, self.window_secs));
        let dropped = before - self.entries.len();
        self.expired += dropped as u64;
        dropped
    }

    /// Receipts still inside their window, oldest first.
    #[must_use]
    pub fn live(&self, now: u64) -> Vec<PendingReceipt> {
        self.entries
            .iter()
            .copied()
            .filter(|receipt| receipt.is_live(now, self.window_secs))
            .collect()
    }

    /// Everything queued, live or not.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the queue is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// How many receipts this queue has voided since it was created.
    #[must_use]
    pub const fn expired(&self) -> u64 {
        self.expired
    }

    /// Drop everything that was submitted successfully.
    pub fn clear_submitted(&mut self, submitted: &[PendingReceipt]) {
        self.entries.retain(|receipt| !submitted.contains(receipt));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: u64 = 3_600;
    const WINDOW: u64 = 72 * HOUR;

    fn receipt(recorded_at: u64) -> PendingReceipt {
        PendingReceipt {
            work_id: [1; 32],
            bytes: 1024,
            epoch: 5,
            recorded_at,
            signature: [0; 64],
        }
    }

    #[test]
    fn a_receipt_settles_for_three_days_and_then_does_not() {
        let mut queue = ReceiptQueue::new(WINDOW);
        assert!(queue.enqueue(receipt(1_000), 1_000).is_ok());
        assert_eq!(queue.live(1_000 + WINDOW).len(), 1);
        assert_eq!(queue.live(1_001 + WINDOW).len(), 0);
    }

    #[test]
    fn a_late_receipt_is_refused_at_the_door() {
        let mut queue = ReceiptQueue::new(WINDOW);
        assert!(queue.enqueue(receipt(0), 4 * 86_400).is_err());
        assert!(queue.is_empty());
        assert_eq!(queue.expired(), 1);
    }

    #[test]
    fn pruning_counts_what_it_dropped() {
        let mut queue = ReceiptQueue::new(WINDOW);
        queue.enqueue(receipt(0), 0).expect("fresh");
        queue
            .enqueue(receipt(3 * 86_400), 3 * 86_400)
            .expect("fresh");
        assert_eq!(queue.len(), 2);
        assert_eq!(queue.prune(3 * 86_400 + WINDOW + 1), 2);
        assert_eq!(queue.expired(), 2);
    }

    #[test]
    fn a_submitted_receipt_leaves_the_queue() {
        let mut queue = ReceiptQueue::new(WINDOW);
        queue.enqueue(receipt(10), 10).expect("fresh");
        let live = queue.live(10);
        queue.clear_submitted(&live);
        assert!(queue.is_empty());
    }
}
