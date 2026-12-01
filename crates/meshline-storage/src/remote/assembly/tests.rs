// SPDX-License-Identifier: GPL-3.0-or-later
//! 拼装表的期限：一直在推进的慢传输不许过期，停工的传输必须过期。
//!
//! 时钟是 `tokio::time::Instant`，测试把它冻住再往前拨，所以这两条在快机器和慢机器上结论一样。

use std::time::Duration;

use meshline_core::{BlobId, NodeId};

use super::*;

fn peer() -> NodeId {
    NodeId::from_bytes([3; NodeId::LEN])
}

fn key() -> ShardKey {
    ShardKey::new(BlobId::from_bytes([9; BlobId::LEN]), 0, 0, 0)
}

fn bytes(seed: u8) -> Vec<u8> {
    (0..48).map(|offset| offset as u8 ^ seed).collect()
}

#[tokio::test(start_paused = true)]
async fn a_transfer_that_keeps_making_progress_does_not_expire() {
    let assemblies = Assemblies::new();
    let (first, second) = (bytes(1), bytes(2));
    let total = (first.len() + second.len()) as u32;
    let meta = |index| ChunkMeta::new(index, 2, total);

    assemblies
        .accept(&peer(), &key(), meta(0), &first)
        .expect("the first chunk is accepted");
    // 比期限少一秒的停顿：一条慢链路上一段之间可以隔这么久。
    tokio::time::advance(partial_ttl() - Duration::from_secs(1)).await;
    assemblies
        .accept(&peer(), &key(), meta(1), &second)
        .expect("a slow but live transfer keeps its place");
    let whole = assemblies
        .commit(&peer(), &key(), meta(0))
        .expect("the shard is complete");
    assert_eq!(whole.len(), total as usize);
}

#[tokio::test(start_paused = true)]
async fn a_stalled_transfer_expires_and_loses_its_place() {
    let assemblies = Assemblies::new();
    let (first, second) = (bytes(3), bytes(4));
    let total = (first.len() + second.len()) as u32;
    let meta = |index| ChunkMeta::new(index, 2, total);

    assemblies
        .accept(&peer(), &key(), meta(0), &first)
        .expect("the first chunk is accepted");
    tokio::time::advance(partial_ttl() + Duration::from_secs(1)).await;
    // 停工太久：这一份已经没了，第二段开出一份新的、只有一段的分段。
    assemblies
        .accept(&peer(), &key(), meta(1), &second)
        .expect("a fresh attempt is accepted");
    assert_eq!(
        assemblies.commit(&peer(), &key(), meta(0)),
        Err(Refusal::Malformed),
        "a shard whose first chunk expired is not silently completed"
    );
}

#[test]
fn the_idle_deadline_covers_the_slowest_supported_link() {
    // 16 MiB 按 64 KiB/s 要 256 秒；再加一次往返与重试的预算，期限必须远远超过它。
    assert!(
        partial_ttl() > Duration::from_secs(256),
        "a legally slow chunk must not expire mid-transfer: {:?}",
        partial_ttl()
    );
    assert!(
        partial_ttl() < Duration::from_secs(60 * 60),
        "and it must end"
    );
}
