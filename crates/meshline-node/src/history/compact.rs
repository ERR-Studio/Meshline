// SPDX-License-Identifier: GPL-3.0-or-later
//! 有界淘汰：消息条数超过上限时重写日志，丢掉最旧的那几条。
//!
//! 重写走的是原子发布（临时名 → fsync → rename），所以淘汰期间掉电只会留下旧日志或新日志。
//! 淘汰只作用于**旧记录**：还在上限内的消息与它们的隐藏记录原样保留。

use std::collections::BTreeSet;

use super::{History, Log, MAX_RECORDS_PER_CONVERSATION, NodeError, Record, log};

impl History {
    pub(super) fn enforce_cap(&self, key: &str, log: &mut Log) -> Result<(), NodeError> {
        let total = log
            .records
            .iter()
            .filter(|record| matches!(record, Record::Message { .. }))
            .count();
        let excess = total.saturating_sub(MAX_RECORDS_PER_CONVERSATION);
        if excess == 0 {
            return Ok(());
        }
        let mut seen = 0_usize;
        let mut survivors = BTreeSet::new();
        for record in &log.records {
            if let Record::Message { id, .. } = record {
                if seen >= excess {
                    survivors.insert(*id);
                }
                seen += 1;
            }
        }
        let kept: Vec<Record> = log
            .records
            .iter()
            .filter(|record| match record {
                Record::Message { id, .. } | Record::Hide { id, .. } | Record::State { id, .. } => {
                    survivors.contains(id)
                }
            })
            .cloned()
            .collect();
        log::rewrite(
            self.vault.key(),
            &self.root.join(format!("{key}.log")),
            &kept,
        )?;
        log.records = kept;
        Ok(())
    }
}
