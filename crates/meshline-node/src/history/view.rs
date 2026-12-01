// SPDX-License-Identifier: GPL-3.0-or-later
//! 从日志记录还原出「本端该展示哪些消息」。
//!
//! 一份日志里混着三种记录：消息、状态推进、软删除。可见列表按写入顺序排列，状态取最后一次推进，
//! 被软删除的不出现——但它们在日志里都还在。

use std::collections::{BTreeMap, BTreeSet};

use meshline_core::MessageId;

use super::{Entry, Log, Record};

/// 按记录顺序还原出可见消息：软删除的不出现，状态取最后一次推进。
pub(super) fn visible(log: &Log) -> Vec<Entry> {
    let mut entries: Vec<Entry> = Vec::new();
    let mut index: BTreeMap<MessageId, usize> = BTreeMap::new();
    let mut hidden: BTreeSet<MessageId> = BTreeSet::new();
    for record in &log.records {
        match record {
            Record::Message {
                seq,
                id,
                direction,
                sender,
                sent_at_ms,
                state,
                body,
            } => {
                index.insert(*id, entries.len());
                entries.push(Entry {
                    seq: *seq,
                    id: *id,
                    direction: *direction,
                    sender: *sender,
                    sent_at_ms: *sent_at_ms,
                    state: *state,
                    body: body.clone(),
                });
            }
            Record::State { id, state, .. } => {
                if let Some(position) = index.get(id) {
                    if let Some(entry) = entries.get_mut(*position) {
                        entry.state = *state;
                    }
                }
            }
            Record::Hide { id, .. } => {
                hidden.insert(*id);
            }
        }
    }
    entries
        .into_iter()
        .filter(|entry| !hidden.contains(&entry.id))
        .collect()
}
