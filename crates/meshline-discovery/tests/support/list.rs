// SPDX-License-Identifier: GPL-3.0-or-later
//! bootstrap 列表的测试夹具：条目、创世版本、以及一条可用的签名链。
//!
//! 这是**数据**夹具，不是发现算法的替身：链与签名都是真的，只是内容由测试挑。

use meshline_discovery::bootstrap::{BootstrapEntry, Chain, GENESIS_THRESHOLD, Publication};

use super::Keys;

/// 一条条目的集合，运营者按 `operator_of` 分配。
pub fn entries(peers: &[u8], operator_of: &dyn Fn(u8) -> u8, added_at: u64) -> Vec<BootstrapEntry> {
    peers
        .iter()
        .map(|peer| {
            BootstrapEntry::new(
                [*peer; 32],
                vec![format!("/ip4/198.51.100.{peer}/tcp/4001")],
                added_at,
                [operator_of(*peer); 32],
            )
            .expect("valid entry")
        })
        .collect()
}

/// 每个条目一个不同运营者，方便凑出 3 个运营者签名。
pub fn distinct_operators(peer: u8) -> u8 {
    peer
}

/// 一段连续的 peer 标识。
pub fn peers(range: std::ops::RangeInclusive<u8>) -> Vec<u8> {
    range.collect()
}

/// 创世版本：给定条目，4 把创世钥匙签名。返回链与它的摘要。
pub fn genesis_chain(keys: &Keys, peers: &[u8], added_at: u64) -> (Chain, [u8; 32]) {
    let publication = Publication::new(
        1,
        [0u8; 32],
        entries(peers, &distinct_operators, added_at),
        added_at,
    )
    .expect("a version with entries")
    .seal(&keys.signers(GENESIS_THRESHOLD))
    .expect("signed");
    let digest = publication.digest().expect("digest");
    (
        Chain::genesis(publication, keys.ring.clone()).expect("a valid genesis list"),
        digest,
    )
}
