// SPDX-License-Identifier: GPL-3.0-or-later
//! 配额账本：字节与片数两条上界，以及「重启之后按盘上的事实重来」。

use meshline_core::{BlobId, NodeId};

use super::{OverQuota, QuotaConfig, QuotaLedger};
use crate::store::{Held, ShardKey};

fn peer() -> NodeId {
    NodeId::from_bytes([4; NodeId::LEN])
}

fn key(index: u16) -> ShardKey {
    ShardKey::new(BlobId::from_bytes([1; BlobId::LEN]), 0, 0, index)
}

fn ledger() -> QuotaLedger {
    QuotaLedger::new(QuotaConfig {
        max_bytes_per_peer: 100,
        max_shards_per_peer: 10,
    })
}

#[test]
fn a_peer_cannot_exceed_its_byte_budget() {
    let ledger = ledger();
    assert!(ledger.admit(&peer(), &key(0), 60).is_ok());
    assert_eq!(
        ledger.admit(&peer(), &key(1), 60),
        Err(OverQuota {
            used: 60,
            limit: 100
        })
    );
    assert_eq!(ledger.used(&peer()), 60, "a refused shard is not counted");
}

#[test]
fn one_peer_cannot_spend_another_peers_budget() {
    let ledger = ledger();
    assert!(ledger.admit(&peer(), &key(0), 100).is_ok());
    let other = NodeId::from_bytes([5; NodeId::LEN]);
    assert!(ledger.admit(&other, &key(0), 100).is_ok());
}

#[test]
fn the_shard_count_is_bounded_too() {
    let ledger = QuotaLedger::new(QuotaConfig {
        max_bytes_per_peer: u64::MAX,
        max_shards_per_peer: 2,
    });
    assert!(ledger.admit(&peer(), &key(0), 1).is_ok());
    assert!(ledger.admit(&peer(), &key(1), 1).is_ok());
    assert!(ledger.admit(&peer(), &key(2), 1).is_err());
}

#[test]
fn a_restarted_ledger_starts_from_what_the_store_holds() {
    let ledger = ledger();
    ledger.reconcile(
        &peer(),
        Some(Held {
            bytes: 90,
            shards: 3,
        }),
    );
    assert_eq!(ledger.used(&peer()), 90);
    assert!(
        ledger.admit(&peer(), &key(9), 20).is_err(),
        "the bytes already on disk were not forgotten"
    );
    assert!(ledger.admit(&peer(), &key(9), 10).is_ok());
    assert_eq!(ledger.used(&peer()), 100);
}
