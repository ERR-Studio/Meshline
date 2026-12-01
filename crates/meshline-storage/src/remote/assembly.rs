//! 分段拼装：把一帧一帧送来的段拼回整片。
//!
//! 拼装表有三道上界，缺一条都会变成一个让对端按自己的节奏吃满本端内存的入口：
//!
//! - **每份多少字节**：整片长度按 [`MAX_SHARD_BYTES`] 封顶，段字节之和不得超过它。
//! - **同时几份**：[`MAX_PARTIALS`] 份。
//! - **一共多少字节**：[`MAX_ASSEMBLY_BYTES`]。
//!
//! 另外每份分段都有一个期限（[`PARTIAL_TTL`]）：一段丢了就永远不会齐，过期即作废，不会有人
//! 靠「发一半」把表占住。
//!
//! 段号是**显式**的，所以拼装与到达顺序无关：同一片的两段谁先到都一样。同一个段号重复送来
//! 只在字节完全相同的时候被当作一次幂等重发（回执丢了、请求重发就是这样），字节不同则是协议
//! 违规——整份作废，不猜哪一段是真的。

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use meshline_core::NodeId;

use super::frame::{ChunkMeta, Refusal};
use crate::{MAX_SHARD_BYTES, store::ShardKey};

/// 同时最多有几份没拼完的分段。
pub const MAX_PARTIALS: usize = 32;

/// 所有没拼完的分段加起来最多占多少字节。
pub const MAX_ASSEMBLY_BYTES: usize = 64 * 1024 * 1024;

/// 一份分段多久之后作废。
pub const PARTIAL_TTL: Duration = Duration::from_secs(60);

type Key = (NodeId, ShardKey);

/// 一份正在拼的分段。
struct Partial {
    count: u16,
    total: u32,
    chunks: BTreeMap<u16, Vec<u8>>,
    bytes: usize,
    opened: Instant,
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
        let mut partials = self.partials.lock().map_err(|_| Refusal::Unavailable)?;
        self.sweep(&mut partials, Instant::now());
        let slot = (*from, *key);
        if !partials.contains_key(&slot) {
            if partials.len() >= MAX_PARTIALS
                || self.total(&partials) + body.len() > MAX_ASSEMBLY_BYTES
            {
                return Err(Refusal::Unavailable);
            }
            partials.insert(
                slot,
                Partial {
                    count: meta.count,
                    total: meta.total,
                    chunks: BTreeMap::new(),
                    bytes: 0,
                    opened: Instant::now(),
                },
            );
        }
        let partial = partials.get_mut(&slot).ok_or(Refusal::Unavailable)?;
        let refusal = if partial.count != meta.count || partial.total != meta.total {
            Some(Refusal::Malformed)
        } else if let Some(existing) = partial.chunks.get(&meta.index) {
            (existing != body).then_some(Refusal::Malformed)
        } else if partial.bytes + body.len() > meta.total as usize {
            Some(Refusal::Malformed)
        } else {
            partial.bytes += body.len();
            partial.chunks.insert(meta.index, body.to_vec());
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

    /// 丢掉过期的那几份。
    fn sweep(&self, partials: &mut BTreeMap<Key, Partial>, now: Instant) {
        partials.retain(|_, partial| now.duration_since(partial.opened) < PARTIAL_TTL);
    }

    fn total(&self, partials: &BTreeMap<Key, Partial>) -> usize {
        partials.values().map(|partial| partial.bytes).sum()
    }
}
