// SPDX-License-Identifier: GPL-3.0-or-later
//! 有界重试策略与计数器。
//!
//! 一次分片搬运最多试几次、每次等多久，都写在一个有名有姓的策略里，而不是散在代码的魔数中。
//! 超时属于**不可达**：对端没应答不代表它手里的字节有问题，所以超时会重试；摘要不符属于
//! **损坏**：重试只会把同一段错字节再来一遍，所以它一次都不重试。

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::{ErasurePolicy, MAX_SHARD_BYTES, stripe};

/// 一次远端分片搬运的重试预算。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RequestPolicy {
    /// 单次尝试等回执的时长。
    pub timeout: Duration,
    /// 总尝试次数（含第一次）。
    pub attempts: u8,
}

impl RequestPolicy {
    /// 生产默认：每次最多等 2 秒，最多 3 次。
    ///
    /// 三次的取法：一次超时可能只是对端在换链路，两次就能盖住一次抖动；再多就只是把一次
    /// 读取拖长成三十秒级的等待，而真正的失联本该尽快让读取路径按「这一片取不到」处理。
    pub const BOUNDED: Self = Self {
        timeout: Duration::from_millis(2_000),
        attempts: 3,
    };

    /// 一次搬运最多花多久（含全部重试），供调用方估读取上界。
    #[must_use]
    pub const fn budget(&self) -> Duration {
        self.timeout.saturating_mul(self.attempts as u32)
    }

    /// 一次尝试的预算，按载荷长度放宽。
    ///
    /// `timeout` 是「对端该在多久之内开口」；把整帧字节推上链路还要时间，这段不该被算成
    /// 不可达。按 [`ASSUMED_MIN_BYTES_PER_SEC`] 换算出一份保守的传输时间加上去——慢链路只是
    /// 用满自己的时间，不会因为慢被判为失联。
    #[must_use]
    pub fn budget_for(&self, payload_len: usize) -> Duration {
        let seconds = payload_len as f64 / ASSUMED_MIN_BYTES_PER_SEC as f64;
        self.timeout
            .saturating_add(Duration::from_secs_f64(seconds))
    }
}

/// 一整份对象的兜底上界：**所有分片的预算之和**，再加上一份固定开销。
///
/// 这个数是父期限，每片自己的 [`RequestPolicy::budget_for`] 是子期限；父小于子就意味着一次合法
/// 的搬运会在中途被判超时，而它并不会停——剩下的分片照样落到对端，却没有清单认领它们。所以父
/// 不能独立算成某个常数，只能由子加出来。
///
/// 它只在搬运线程卡死时才会用上：正常路径在最后一片落位时就返回了。
///
/// 分片大小与片数都取**条带划分**的真实值（[`crate::stripe::plan`]），不是「密文长度 ÷ 片数」：
/// 一个对象是 `条带数 × (k+m)` 片，每片 `ceil(len / (k × 条带数))` 字节，用错模型会让父期限比子
/// 期限之和还小，正是这个函数要防的那件事。
#[must_use]
pub fn object_budget(
    policy: RequestPolicy,
    erasure: ErasurePolicy,
    ciphertext_len: u64,
) -> Duration {
    let slots = u32::from(erasure.data_shards()) + u32::from(erasure.parity_shards());
    let attempts = u32::from(policy.attempts.max(1));
    // 切不出条带的对象（大到超出 u16 条带号）本来就会在写入时报错；这里的期限按单片算，够它走到那一步。
    let (shard_bytes, shards) = stripe::plan(ciphertext_len, erasure)
        .map_or((MAX_SHARD_BYTES, slots), |plan| {
            (plan.shard_size, slots.saturating_mul(u32::from(plan.count)))
        });
    // 每次尝试搬的是一整帧，不是一片：分片大小之外还有帧头，子期限按帧算，父期限就得按帧算。
    policy
        .budget_for(shard_bytes.saturating_add(super::frame::OVERHEAD))
        .saturating_mul(attempts)
        .saturating_mul(shards.max(1))
        .saturating_add(OBJECT_OVERHEAD)
}

/// 搬运线程本身的固定开销：一次拨号、一次锁、一次清单写入。
const OBJECT_OVERHEAD: Duration = Duration::from_secs(5);

/// 换算传输预算时假设的最低吞吐：64 KiB/s。
///
/// 这是「一条还能用」的链路的下限，不是对任何真实链路的性能声明；LoRa 这类低速链路的分片本来
/// 就小，byte-level 的换算对它们同样成立。数值只影响超时预算，不影响重试次数与任何策略。
pub const ASSUMED_MIN_BYTES_PER_SEC: u64 = 64 * 1024;

impl Default for RequestPolicy {
    fn default() -> Self {
        Self::BOUNDED
    }
}

/// 远端搬运的计数。观测用，不参与任何决策。
#[derive(Default)]
pub(crate) struct Counters {
    pub(crate) puts: AtomicU64,
    pub(crate) gets: AtomicU64,
    pub(crate) retries: AtomicU64,
    pub(crate) unreachable: AtomicU64,
    pub(crate) corrupt: AtomicU64,
    pub(crate) refused: AtomicU64,
    pub(crate) untrusted: AtomicU64,
    pub(crate) stray_replies: AtomicU64,
}

impl Counters {
    pub(crate) fn bump(counter: &AtomicU64) {
        counter.fetch_add(1, Ordering::Relaxed);
    }
}

/// 计数的一份快照。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Counts {
    /// 发出过的存放请求。
    pub puts: u64,
    /// 发出过的取回请求。
    pub gets: u64,
    /// 因超时或链路故障而重试的次数。
    pub retries: u64,
    /// 按「对端不可达」收场的次数。
    pub unreachable: u64,
    /// 收到的摘要不符次数。
    pub corrupt: u64,
    /// 对端明确拒绝的次数。
    pub refused: u64,
    /// 身份没通过校验的次数。
    pub untrusted: u64,
    /// 对不上任何在途请求的回执。
    pub stray_replies: u64,
}

impl Counters {
    pub(crate) fn snapshot(&self) -> Counts {
        let read = |counter: &AtomicU64| counter.load(Ordering::Relaxed);
        Counts {
            puts: read(&self.puts),
            gets: read(&self.gets),
            retries: read(&self.retries),
            unreachable: read(&self.unreachable),
            corrupt: read(&self.corrupt),
            refused: read(&self.refused),
            untrusted: read(&self.untrusted),
            stray_replies: read(&self.stray_replies),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_attempt_budget_grows_with_the_shard() {
        let policy = RequestPolicy::BOUNDED;
        let tiny = policy.budget_for(64 * 1024);
        let largest = policy.budget_for(crate::stripe::MAX_SHARD_BYTES);
        assert_eq!(tiny, policy.timeout + Duration::from_secs(1));
        assert!(
            largest > Duration::from_secs(250),
            "a 16 MiB shard gets minutes, not the 2 s meant for a reply: {largest:?}"
        );
        assert!(largest > tiny);
    }

    #[test]
    fn an_empty_payload_costs_only_the_base_timeout() {
        assert_eq!(
            RequestPolicy::BOUNDED.budget_for(0),
            RequestPolicy::BOUNDED.timeout
        );
    }

    #[test]
    fn the_full_budget_covers_every_attempt() {
        assert_eq!(RequestPolicy::BOUNDED.budget(), Duration::from_secs(6));
    }
}
