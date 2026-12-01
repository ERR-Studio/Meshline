// SPDX-License-Identifier: GPL-3.0-or-later
//! 一个会话的路径状态机：三个回退触发、以及中继会话上的直连探测。
//!
//! 状态机不读时钟：调用方把「从会话开始算起的经过时间」传进来，所以测试可以用虚拟时钟精确
//! 断言回退时刻，不需要 sleep。

use std::time::Duration;

use super::{DialPolicy, Route, Trigger};

/// 一个会话当前的路由选择。
#[derive(Clone, Copy, Debug)]
pub struct PathPolicy {
    policy: DialPolicy,
    route: Route,
    failures: u8,
    relay_since: Option<Duration>,
}

impl PathPolicy {
    /// 新会话一律从直连开始（`C-NET-1`）。
    #[must_use]
    pub const fn new(policy: DialPolicy) -> Self {
        Self {
            policy,
            route: Route::Direct,
            failures: 0,
            relay_since: None,
        }
    }

    /// 时序参数。
    #[must_use]
    pub const fn policy(&self) -> DialPolicy {
        self.policy
    }

    /// 当前路由。
    #[must_use]
    pub const fn route(&self) -> Route {
        self.route
    }

    /// 连续打洞失败次数。
    #[must_use]
    pub const fn failures(&self) -> u8 {
        self.failures
    }

    /// 直连拨号失败后调用。`elapsed` 是这一次尝试实际花掉的时间。
    ///
    /// 只有真的等满 [`DialPolicy::direct_timeout`] 才算触发；快速失败（例如对端拒绝）不构成
    /// 回退理由，还要继续试直连。
    pub fn on_direct_dial(&mut self, now: Duration, elapsed: Duration) -> Option<Trigger> {
        if elapsed < self.policy.direct_timeout {
            return None;
        }
        self.promote(now, Trigger::DirectTimeout)
    }

    /// 一次 DCUtR 打洞失败。
    pub fn on_hole_punch_failure(&mut self, now: Duration) -> Option<Trigger> {
        self.failures = self.failures.saturating_add(1);
        if self.failures < self.policy.hole_punch_failures_before_relay {
            return None;
        }
        self.promote(
            now,
            Trigger::HolePunchFailures {
                count: self.failures,
            },
        )
    }

    /// 观察到对称 NAT 的端口随机化行为。
    pub fn on_symmetric_nat(&mut self, now: Duration) -> Option<Trigger> {
        self.promote(now, Trigger::SymmetricNat)
    }

    /// 直连已经建立（打洞成功、DCUtR 升级完成，或本来就是直连）。
    ///
    /// 这会把会话切回直连并清空失败计数——包括从两侧都是中继的状态切回来。
    pub fn on_direct_connection(&mut self) {
        self.route = Route::Direct;
        self.failures = 0;
        self.relay_since = None;
    }

    /// 中继会话是否已经到了下一次直连探测的时间（ADR-0004：每 10 分钟）。
    #[must_use]
    pub fn probe_due(&self, now: Duration) -> bool {
        match (self.route, self.relay_since) {
            (Route::Relay, Some(since)) => {
                now.saturating_sub(since) >= self.policy.direct_probe_interval
            }
            _ => false,
        }
    }

    /// 记录一次直连探测的结果：成功立刻切回直连，失败则继续留在中继并重新计时。
    pub fn on_direct_probe(&mut self, now: Duration, succeeded: bool) -> Option<Route> {
        if succeeded {
            self.on_direct_connection();
            return Some(Route::Direct);
        }
        if self.route == Route::Relay {
            self.relay_since = Some(now);
        }
        None
    }

    fn promote(&mut self, now: Duration, trigger: Trigger) -> Option<Trigger> {
        if self.route == Route::Relay {
            return None;
        }
        self.route = Route::Relay;
        self.relay_since = Some(now);
        Some(trigger)
    }
}
