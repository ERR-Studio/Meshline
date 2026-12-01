// SPDX-License-Identifier: GPL-3.0-or-later
//! rendezvous hashing 的哈希函数（ADR-0005 §4 的分布打分）。
//!
//! 打分只需要稳定与廉价，不承担内容寻址，所以这里用 xxh3 而不是 BLAKE3：把密码学哈希塞进
//! 每个候选节点的排序里既慢又没有意义。`score` 对同一个 `(seed, node, index)` 永远给出同一个值。

use meshline_core::NodeId;
use twox_hash::xxhash64::Hasher;

pub(crate) fn stripe_seed(seed: u64, stripe: u16) -> u64 {
    seed ^ (u64::from(stripe).wrapping_mul(0x9e37_79b9_7f4a_7c15))
}

/// 一个节点在一个分片上的 rendezvous 分数。
pub(crate) fn score(seed: u64, node: &NodeId, index: u16) -> u64 {
    let mut key = [0_u8; NodeId::LEN + 2];
    key[..NodeId::LEN].copy_from_slice(node.as_bytes());
    key[NodeId::LEN..].copy_from_slice(&index.to_le_bytes());
    Hasher::oneshot(seed, &key)
}
