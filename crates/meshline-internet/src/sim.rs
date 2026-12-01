// SPDX-License-Identifier: GPL-3.0-or-later
//! 确定性的 NAT / 打洞模型——**测试模型，不是网络实现**。
//!
//! 真实的 NAT 环境（移动网络、对称 NAT、桌面防火墙）无法在 CI 里复现，但 ADR-0004 的回退时序
//! 必须被精确断言：直连超时、连续两次 DCUtR 失败、对称 NAT 端口随机化，以及中继会话上每 10 分钟
//! 一次的直连探测。这个模型把每种 NAT 行为的**结果与耗时**写成固定规则，用虚拟时间推进，
//! 因此测试可以断言「第 8 秒回退」「300 毫秒内两次失败」这类事实，而不依赖任何真实网络。
//!
//! 真实打洞的接线由 `tests/` 里的进程内 swarm 验证（中继、直连、帧协议）；本模块不参与任何
//! 生产路径，也不被 `meshline-node` 引用。

use std::time::Duration;

use crate::plan::{Path, RelayAvailability};

mod nat;
mod session;

use crate::policy::{DialPolicy, Route, Trigger};
pub use nat::{
    HOLE_PUNCH_FAILURE_LATENCY, NatProfile, PUNCH_LATENCY, RELAY_LATENCY, SYMMETRY_DETECTION,
};
pub use session::Session;

/// 一次连接尝试的记录。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Attempt {
    /// 走的是哪条路径。
    pub path: Path,
    /// 相对会话开始的时刻。
    pub at: Duration,
    /// 结果。
    pub outcome: Outcome,
}

/// 一次尝试的结果。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outcome {
    /// 直连打通。
    Punched,
    /// 打洞失败（收到失败事件）。
    HolePunchFailed,
    /// 没有任何回应，等到超时。
    TimedOut,
    /// 中继建立成功。
    Relayed,
}

/// 一个场景的输入。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Scenario {
    /// 发起方所在网络的 NAT 行为。
    pub dialer: NatProfile,
    /// 接受方所在网络的 NAT 行为。
    pub listener: NatProfile,
    /// 是否有可用的中继。
    pub relay: RelayAvailability,
    /// 时序参数（ADR-0004 默认值）。
    pub policy: DialPolicy,
    /// 中继建立之后，NAT 是否变好（用来验证「中继不粘住」）。
    pub recovers: bool,
}

impl Scenario {
    /// 两端都在全锥形 NAT 后，且没有中继——直连应当成功。
    #[must_use]
    pub const fn direct_only(dialer: NatProfile, listener: NatProfile) -> Self {
        Self {
            dialer,
            listener,
            relay: RelayAvailability::Unavailable,
            policy: DialPolicy::ADR_0004,
            recovers: false,
        }
    }

    /// 追加一个可用中继。
    #[must_use]
    pub const fn with_relay(mut self) -> Self {
        self.relay = RelayAvailability::Available;
        self
    }

    /// 让 NAT 在中继建立之后变好。
    #[must_use]
    pub const fn recovering(mut self) -> Self {
        self.recovers = true;
        self
    }

    /// 覆盖时序参数。
    #[must_use]
    pub const fn with_policy(mut self, policy: DialPolicy) -> Self {
        self.policy = policy;
        self
    }

    /// 跑一遍场景。
    #[must_use]
    pub fn run(&self) -> Session {
        let mut attempts = Vec::new();
        let mut trigger = None;
        let mut route = None;
        let mut elapsed = Duration::ZERO;

        match self.direct_outcome() {
            DirectOutcome::Punched => {
                attempts.push(Attempt {
                    path: Path::Direct,
                    at: PUNCH_LATENCY,
                    outcome: Outcome::Punched,
                });
                route = Some(Route::Direct);
                elapsed = PUNCH_LATENCY;
            }
            DirectOutcome::SymmetricNat => {
                attempts.push(Attempt {
                    path: Path::Direct,
                    at: SYMMETRY_DETECTION,
                    outcome: Outcome::HolePunchFailed,
                });
                trigger = Some(Trigger::SymmetricNat);
                elapsed = SYMMETRY_DETECTION;
            }
            DirectOutcome::PunchesFail => {
                let failures = self.policy.hole_punch_failures_before_relay;
                for index in 0..failures {
                    let at = HOLE_PUNCH_FAILURE_LATENCY * u32::from(index + 1);
                    attempts.push(Attempt {
                        path: Path::Direct,
                        at,
                        outcome: Outcome::HolePunchFailed,
                    });
                    elapsed = at;
                }
                trigger = Some(Trigger::HolePunchFailures { count: failures });
            }
            DirectOutcome::Timeout => {
                attempts.push(Attempt {
                    path: Path::Direct,
                    at: self.policy.direct_timeout,
                    outcome: Outcome::TimedOut,
                });
                trigger = Some(Trigger::DirectTimeout);
                elapsed = self.policy.direct_timeout;
            }
        }

        if route.is_none() && self.relay == RelayAvailability::Available {
            elapsed += RELAY_LATENCY;
            attempts.push(Attempt {
                path: Path::Relay,
                at: elapsed,
                outcome: Outcome::Relayed,
            });
            route = Some(Route::Relay);
        }

        if route == Some(Route::Relay) && self.recovers {
            elapsed += self.policy.direct_probe_interval;
            attempts.push(Attempt {
                path: Path::Direct,
                at: elapsed,
                outcome: Outcome::Punched,
            });
            route = Some(Route::Direct);
        }

        Session {
            route,
            elapsed,
            attempts,
            trigger,
        }
    }

    /// 直连这一步会发生什么。
    fn direct_outcome(&self) -> DirectOutcome {
        if self.dialer == NatProfile::Symmetric {
            return DirectOutcome::SymmetricNat;
        }
        if self.dialer == NatProfile::Blocking || self.listener == NatProfile::Blocking {
            return DirectOutcome::Timeout;
        }
        if self.listener == NatProfile::Symmetric || self.listener == NatProfile::PortRestricted {
            return DirectOutcome::PunchesFail;
        }
        DirectOutcome::Punched
    }
}

enum DirectOutcome {
    Punched,
    SymmetricNat,
    PunchesFail,
    Timeout,
}
