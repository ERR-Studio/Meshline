// SPDX-License-Identifier: GPL-3.0-or-later
//! 打洞与中继回退的时序策略（ADR-0004）。
//!
//! ADR-0004 把规格 §9 第 3 项的几个数字定下来了，本文件是它们唯一的落点：
//!
//! - 直连尝试让 QUIC 与 TCP **并行**拨号，不分先后（[`DIRECT_TRANSPORTS`]）。
//! - 回退到中继恰好有三个触发条件，各自独立：直连超时 [`DEFAULT_DIRECT_TIMEOUT`]、
//!   连续两次 DCUtR 打洞失败 [`DEFAULT_HOLE_PUNCH_FAILURES`]、以及观察到对称 NAT 端口随机化。
//! - 晋升到中继后，每 [`DEFAULT_DIRECT_PROBE_INTERVAL`] 探测一次直连；直连一旦成功立刻切回。
//!   中继会话因此永远不会粘住。
//!
//! 三个数值都带同样的默认值并且可配置。状态机不读时钟：调用方把「从会话开始算起的经过时间」
//! 传进来，所以测试可以用虚拟时钟精确断言回退时刻，不需要 sleep。

use std::time::Duration;

/// 直连失败、转入中继前的等待时长（ADR-0004）。
pub const DEFAULT_DIRECT_TIMEOUT: Duration = Duration::from_secs(8);

/// 连续多少次 DCUtR 打洞失败后转入中继（ADR-0004）。
pub const DEFAULT_HOLE_PUNCH_FAILURES: u8 = 2;

/// 中继会话上重新探测直连的间隔（ADR-0004）。
pub const DEFAULT_DIRECT_PROBE_INTERVAL: Duration = Duration::from_secs(600);

/// 直连尝试并行使用的传输（ADR-0004：并行拨号，不分先后）。
pub const DIRECT_TRANSPORTS: [DirectTransport; 2] = [DirectTransport::Quic, DirectTransport::Tcp];

/// 直连可以走的传输。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DirectTransport {
    /// QUIC（自带 TLS 与多路复用）。
    Quic,
    /// TCP + Noise + yamux。
    Tcp,
}

/// 本次会话走的是直连还是中继。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Route {
    /// 两端直接相连（打洞成功或本来就在同一网络）。
    Direct,
    /// 经可选中继转发。
    Relay,
}

/// 让会话转入中继的原因。三个原因各自独立触发。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Trigger {
    /// 直连拨号超过 [`DialPolicy::direct_timeout`]。
    DirectTimeout,
    /// 连续 [`DialPolicy::hole_punch_failures_before_relay`] 次 DCUtR 打洞失败。
    HolePunchFailures {
        /// 累计的连续失败次数。
        count: u8,
    },
    /// 观察到对称 NAT 把源端口随机化，直连从原理上不可靠。
    SymmetricNat,
}

/// 打洞与回退的时序参数。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DialPolicy {
    /// 直连拨号的超时。
    pub direct_timeout: Duration,
    /// 连续几次打洞失败后回退。
    pub hole_punch_failures_before_relay: u8,
    /// 中继会话上探测直连的间隔。
    pub direct_probe_interval: Duration,
}

impl Default for DialPolicy {
    /// ADR-0004 的默认值。
    fn default() -> Self {
        Self::ADR_0004
    }
}

impl DialPolicy {
    /// ADR-0004 认可的默认参数；`Default` 与装配层都取这一份。
    pub const ADR_0004: Self = Self {
        direct_timeout: DEFAULT_DIRECT_TIMEOUT,
        hole_punch_failures_before_relay: DEFAULT_HOLE_PUNCH_FAILURES,
        direct_probe_interval: DEFAULT_DIRECT_PROBE_INTERVAL,
    };

    /// 覆盖直连超时。
    #[must_use]
    pub const fn with_direct_timeout(mut self, timeout: Duration) -> Self {
        self.direct_timeout = timeout;
        self
    }

    /// 覆盖回退所需的连续打洞失败次数。
    #[must_use]
    pub const fn with_hole_punch_failures(mut self, failures: u8) -> Self {
        self.hole_punch_failures_before_relay = failures;
        self
    }

    /// 覆盖中继会话上的直连探测间隔。
    #[must_use]
    pub const fn with_direct_probe_interval(mut self, interval: Duration) -> Self {
        self.direct_probe_interval = interval;
        self
    }
}

mod path;

pub use path::PathPolicy;

#[cfg(test)]
mod tests;
