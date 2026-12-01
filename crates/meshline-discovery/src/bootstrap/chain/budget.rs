// SPDX-License-Identifier: GPL-3.0-or-later
//! 对称差预算与运营者集合的计算（ADR-0012 第 3 节）。
//!
//! 预算的基准是 `anchor`，不是上一版：把基准钉在 anchor 上，小步改动才会累积。

use std::collections::BTreeSet;

use crate::bootstrap::publication::Publication;

/// 候选版本与 `anchor` 的对称差，以及 `anchor` 的条目数。
pub(super) fn drift(anchor: &Publication, candidate: &Publication) -> (usize, usize) {
    let anchor_file: BTreeSet<&[u8; 32]> = anchor
        .entries()
        .iter()
        .map(|entry| entry.peer_id())
        .collect();
    let candidate_file: BTreeSet<&[u8; 32]> = candidate
        .entries()
        .iter()
        .map(|entry| entry.peer_id())
        .collect();
    let added = candidate_file.difference(&anchor_file).count();
    let removed = anchor_file.difference(&candidate_file).count();
    (added + removed, anchor_file.len())
}

/// `anchor` 列表里的运营者集合（去重）。
pub(super) fn operators(anchor: &Publication) -> Vec<[u8; 32]> {
    let mut operators: Vec<[u8; 32]> = anchor
        .entries()
        .iter()
        .map(|entry| *entry.operator())
        .collect();
    operators.sort();
    operators.dedup();
    operators
}
