// SPDX-License-Identifier: GPL-3.0-or-later
//! The submission seam, and an in-memory chain for tests.
//!
//! `meshline-node` wires a real chain client behind [`ReceiptSubmitter`] and
//! [`crate::ChainClient`]; the rest of the software never sees the difference. That is what keeps
//! the message and storage services free of any chain dependency beyond this crate's types
//! (`C-INC-5`, `C-EXT-3`).

use crate::{ChainReceipt, IncentiveError, PendingReceipt, WorkRecord, receipt::ReceiptQueue};

/// Submits verified receipts to whichever chain client is wired up.
pub trait ReceiptSubmitter {
    /// Submit one batch. The batch is already inside its window when this is called.
    ///
    /// # Errors
    ///
    /// Returns the chain client's rejection.
    fn submit(&mut self, batch: &[PendingReceipt]) -> Result<ChainReceipt, IncentiveError>;
}

/// Submits contribution work records to the chain.
pub trait WorkSubmitter {
    /// Submit one record.
    ///
    /// # Errors
    ///
    /// Returns the chain client's rejection.
    fn submit_work(&mut self, record: &WorkRecord) -> Result<ChainReceipt, IncentiveError>;
}

/// What one flush attempt achieved.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct FlushOutcome {
    /// Receipts the chain accepted.
    pub accepted: usize,
    /// Receipts dropped because their window had closed.
    pub expired: usize,
    /// Receipts still queued for the next attempt (chain unreachable, or not tried).
    pub remaining: usize,
}

/// Hand the queue's live receipts to the chain, then drop the ones that landed.
///
/// A chain that is unreachable leaves the queue untouched: nothing is dropped on a failed attempt
/// except by expiry, so a node that spends a day offline does not lose a day of earnings.
///
/// # Errors
///
/// Returns the chain client's rejection; the queue is unchanged in that case.
pub fn flush<S: ReceiptSubmitter>(
    queue: &mut ReceiptQueue,
    submitter: &mut S,
    now: u64,
) -> Result<FlushOutcome, IncentiveError> {
    let expired = queue.prune(now);
    let live = queue.live(now);
    if live.is_empty() {
        return Ok(FlushOutcome {
            accepted: 0,
            expired,
            remaining: 0,
        });
    }
    let _receipt = submitter.submit(&live)?;
    queue.clear_submitted(&live);
    Ok(FlushOutcome {
        accepted: live.len(),
        expired,
        remaining: queue.len(),
    })
}
