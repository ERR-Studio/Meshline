//! 有界重试策略与计数器。
//!
//! 一次分片搬运最多试几次、每次等多久，都写在一个有名有姓的策略里，而不是散在代码的魔数中。
//! 超时属于**不可达**：对端没应答不代表它手里的字节有问题，所以超时会重试；摘要不符属于
//! **损坏**：重试只会把同一段错字节再来一遍，所以它一次都不重试。

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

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
}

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
