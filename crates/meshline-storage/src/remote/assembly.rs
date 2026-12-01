// SPDX-License-Identifier: GPL-3.0-or-later
//! 分段拼装：把一帧一帧送来的段拼回整片。
//!
//! 拼装表有三道上界，缺一条都会变成一个让对端按自己的节奏吃满本端内存的入口：
//!
//! - **每份多少字节**：整片长度按 [`MAX_SHARD_BYTES`] 封顶，段字节之和不得超过它。
//! - **同时几份**：[`MAX_PARTIALS`] 份。
//! - **一共多少字节**：[`MAX_ASSEMBLY_BYTES`]：对**每一段**都成立，不只是「开一份新的」那一刻。
//!
//! 每份还有一个**空闲**期限（[`partial_ttl`]）：一段丢了就永远不会齐，停工太久即作废。期限按
//! 「最慢还成立的链路把一片传完」的预算算，而且每次收到一段就刷新——慢但一直在推进的传输不该
//! 被当成死掉的传输。
//!
//! 段号是**显式**的，所以拼装与到达顺序无关：同一片的两段谁先到都一样。同一个段号重复送来
//! 只在字节完全相同的时候被当作一次幂等重发（回执丢了、请求重发就是这样，也不占预算），字节
//! 不同则是协议违规——整份作废，不猜哪一段是真的。

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::Duration;

use meshline_core::NodeId;
use tokio::time::Instant;

use super::frame::{ChunkMeta, Refusal};
use super::policy::RequestPolicy;
use crate::{MAX_SHARD_BYTES, store::ShardKey};

/// 同时最多有几份没拼完的分段。
pub const MAX_PARTIALS: usize = 32;

/// 所有没拼完的分段加起来最多占多少字节。
pub const MAX_ASSEMBLY_BYTES: usize = 64 * 1024 * 1024;

/// 一份分段在**没有任何进展**多久之后作废。
///
/// 取的是「在还成立的最慢链路上把最大的一片传完」的往返预算，再按重试次数放宽：一段最慢可以
/// 隔这么久才到，再久就不是慢，是停了。
#[must_use]
pub fn partial_ttl() -> Duration {
    let attempts = u32::from(RequestPolicy::BOUNDED.attempts.max(1));
    RequestPolicy::BOUNDED
        .budget_for(MAX_SHARD_BYTES + super::frame::OVERHEAD)
        .saturating_mul(attempts)
}

type Key = (NodeId, ShardKey);

/// 一份正在拼的分段。
struct Partial {
    count: u16,
    total: u32,
    chunks: BTreeMap<u16, Vec<u8>>,
    bytes: usize,
    touched: Instant,
}

/// 分段拼装表。
#[derive(Default)]
pub(crate) struct Assemblies {
    partials: Mutex<BTreeMap<Key, Partial>>,
}

impl Assemblies {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// 收下一段。
    ///
    /// # Errors
    ///
    /// 描述不自洽、整片超过单片上限、段号重复而字节不同、表满或超预算时返回拒绝理由；被拒绝
    /// 的那一份当场作废，不让一次坏传输卡住位置。
    pub(crate) fn accept(
        &self,
        from: &NodeId,
        key: &ShardKey,
        meta: ChunkMeta,
        body: &[u8],
    ) -> Result<(), Refusal> {
        if !meta.is_consistent() || meta.total as usize > MAX_SHARD_BYTES {
            return Err(Refusal::Malformed);
        }
        let now = Instant::now();
        let mut partials = self.partials.lock().map_err(|_| Refusal::Unavailable)?;
        self.sweep(&mut partials, now);
        let slot = (*from, *key);
        let repeat = partials.get(&slot).is_some_and(|partial| {
            partial
                .chunks
                .get(&meta.index)
                .is_some_and(|chunk| chunk.as_slice() == body)
        });
        // 总预算对「新的一份」和「已有的一份再长一段」同样有效：只拦新的一份，几十份各长到
        // 单片上限就绕过了它。幂等重发不占预算，它本来也不会再多存一个字节。
        if !repeat && self.total(&partials) + body.len() > MAX_ASSEMBLY_BYTES {
            return Err(Refusal::Unavailable);
        }
        if !partials.contains_key(&slot) {
            if partials.len() >= MAX_PARTIALS {
                return Err(Refusal::Unavailable);
            }
            partials.insert(
                slot,
                Partial {
                    count: meta.count,
                    total: meta.total,
                    chunks: BTreeMap::new(),
                    bytes: 0,
                    touched: now,
                },
            );
        }
        let partial = partials.get_mut(&slot).ok_or(Refusal::Unavailable)?;
        let refusal = if partial.count != meta.count || partial.total != meta.total {
            Some(Refusal::Malformed)
        } else if let Some(existing) = partial.chunks.get(&meta.index) {
            (existing.as_slice() != body).then_some(Refusal::Malformed)
        } else if partial.bytes + body.len() > meta.total as usize {
            Some(Refusal::Malformed)
        } else {
            partial.bytes += body.len();
            partial.chunks.insert(meta.index, body.to_vec());
            partial.touched = now;
            None
        };
        if refusal.is_some() {
            partials.remove(&slot);
        }
        refusal.map_or(Ok(()), Err)
    }

    /// 把拼齐的整片取出来；不齐就作废并拒绝。
    ///
    /// # Errors
    ///
    /// 没有这一份、段数与整片长度对不上、少了任何一段，或字节总数与声明的长度不符时返回
    /// [`Refusal::Malformed`]。
    pub(crate) fn commit(
        &self,
        from: &NodeId,
        key: &ShardKey,
        meta: ChunkMeta,
    ) -> Result<Vec<u8>, Refusal> {
        let mut partials = self.partials.lock().map_err(|_| Refusal::Unavailable)?;
        self.sweep(&mut partials, Instant::now());
        let Some(partial) = partials.remove(&(*from, *key)) else {
            return Err(Refusal::Malformed);
        };
        let complete = partial.count == meta.count
            && partial.total == meta.total
            && partial.chunks.len() == meta.count as usize
            && (0..meta.count).all(|index| partial.chunks.contains_key(&index))
            && partial.bytes == meta.total as usize;
        if !complete {
            return Err(Refusal::Malformed);
        }
        Ok(partial.chunks.into_values().flatten().collect())
    }

    /// 丢掉停工太久的那几份。
    fn sweep(&self, partials: &mut BTreeMap<Key, Partial>, now: Instant) {
        let deadline = partial_ttl();
        partials.retain(|_, partial| now.duration_since(partial.touched) < deadline);
    }

    fn total(&self, partials: &BTreeMap<Key, Partial>) -> usize {
        partials.values().map(|partial| partial.bytes).sum()
    }
}

#[cfg(test)]
mod tests;
