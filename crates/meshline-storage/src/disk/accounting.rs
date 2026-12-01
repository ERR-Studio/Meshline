// SPDX-License-Identifier: GPL-3.0-or-later
//! 按所有者记账：谁在本端占了多少字节、几片。
//!
//! 记账的**唯一**来源是盘上的分片文件：打开仓库时数一遍，写入成功之后记一笔，删掉一片之后
//! 减一笔。没有单独的日记账文件，也就没有「账本说 5 片、盘上只有 3 片」这种分裂；一次
//! 半途而废的写入留下的是临时文件，它不在分片名单里，也就不会漏进账。

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use meshline_core::NodeId;

use super::scan;
use crate::store::{Held, ShardKey};

/// 一个所有者此刻的占用。
#[derive(Default)]
struct Totals {
    bytes: u64,
    shards: u32,
}

/// 盘上分片的账本。
pub(crate) struct Accounting {
    totals: BTreeMap<NodeId, Totals>,
    sizes: BTreeMap<(NodeId, ShardKey), u64>,
}

impl Accounting {
    /// 从盘上的事实重建账本。
    ///
    /// # Errors
    ///
    /// 目录读不出来时返回错误。
    pub(crate) fn open(root: &Path) -> io::Result<Self> {
        let mut accounting = Self {
            totals: BTreeMap::new(),
            sizes: BTreeMap::new(),
        };
        for (owner, key, len) in scan::walk(root)? {
            accounting.record(&owner, &key, len);
        }
        Ok(accounting)
    }

    /// 记下一片；同一个键重复记只按最后一次的大小算。
    pub(crate) fn record(&mut self, owner: &NodeId, key: &ShardKey, len: u64) {
        let totals = self.totals.entry(*owner).or_default();
        match self.sizes.insert((*owner, *key), len) {
            Some(previous) => {
                totals.bytes = totals.bytes.saturating_sub(previous).saturating_add(len);
            }
            None => {
                totals.bytes = totals.bytes.saturating_add(len);
                totals.shards = totals.shards.saturating_add(1);
            }
        }
    }

    /// 忘掉一片（文件已经删掉或已经不在）。
    pub(crate) fn forget(&mut self, owner: &NodeId, key: &ShardKey) {
        let Some(size) = self.sizes.remove(&(*owner, *key)) else {
            return;
        };
        if let Some(totals) = self.totals.get_mut(owner) {
            totals.bytes = totals.bytes.saturating_sub(size);
            totals.shards = totals.shards.saturating_sub(1);
        }
    }

    /// 一个所有者此刻占了多少。
    pub(crate) fn held(&self, owner: &NodeId) -> Held {
        match self.totals.get(owner) {
            Some(totals) => Held {
                bytes: totals.bytes,
                shards: totals.shards,
            },
            None => Held::EMPTY,
        }
    }

    /// 这个键此刻在不在。
    pub(crate) fn holds(&self, owner: &NodeId, key: &ShardKey) -> bool {
        self.sizes.contains_key(&(*owner, *key))
    }

    /// 全部所有者加起来的分片数。
    pub(crate) fn shards(&self) -> usize {
        self.sizes.len()
    }
}
