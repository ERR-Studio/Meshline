// SPDX-License-Identifier: GPL-3.0-or-later
//! 连接尝试的顺序（规格「2. 网络层」实现约束）。
//!
//! 规格把顺序写死了：先打洞直连，失败后才考虑中继；中继是可选组件，不可达不能让网络不可用。
//! 这里用一个不可构造为「只有中继」的计划来固定这一点。
//!
//! ADR-0004 细化了「直连」这一步：它不是一种传输，而是 QUIC 与 TCP **并行**拨号，见
//! [`crate::policy::DIRECT_TRANSPORTS`]。所以在计划层面「一次直连尝试」覆盖两种传输，中继仍然
//! 只能排在它之后。

/// 一次连接尝试可以走的路径。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Path {
    /// 打洞直连，两端直接通信（QUIC 与 TCP 并行尝试）。
    Direct,
    /// 经可选的中继节点转发。中继只搬密文（规格 §6）。
    Relay,
}

/// 本次连接是否有可用的中继节点。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RelayAvailability {
    /// 手上至少有一个可达的中继候选。
    Available,
    /// 没有中继，或者中继不可达。直连仍然是完整计划。
    Unavailable,
}

/// 对一个对端要依次尝试的路径。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DialPlan {
    attempts: Vec<Path>,
}

impl DialPlan {
    /// 生成连接计划。
    ///
    /// 直连一定排第一；中继只在可用时追加在它后面。没有任何输入能产生「跳过直连」的计划。
    #[must_use]
    pub fn for_peer(relay: RelayAvailability) -> Self {
        let mut attempts = vec![Path::Direct];
        if relay == RelayAvailability::Available {
            attempts.push(Path::Relay);
        }
        Self { attempts }
    }

    /// 依次尝试的路径。
    #[must_use]
    pub fn attempts(&self) -> &[Path] {
        &self.attempts
    }

    /// 是否还留了中继回退。
    #[must_use]
    pub fn has_relay_fallback(&self) -> bool {
        self.attempts.contains(&Path::Relay)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::DIRECT_TRANSPORTS;

    #[test]
    fn direct_is_always_tried_first() {
        for relay in [RelayAvailability::Available, RelayAvailability::Unavailable] {
            let plan = DialPlan::for_peer(relay);
            assert_eq!(plan.attempts()[0], Path::Direct);
        }
    }

    #[test]
    fn relay_is_only_a_fallback() {
        let plan = DialPlan::for_peer(RelayAvailability::Available);
        assert_eq!(plan.attempts(), &[Path::Direct, Path::Relay]);
        assert!(plan.has_relay_fallback());
    }

    #[test]
    fn no_relay_still_yields_a_usable_plan() {
        let plan = DialPlan::for_peer(RelayAvailability::Unavailable);
        assert_eq!(plan.attempts(), &[Path::Direct]);
        assert!(!plan.has_relay_fallback());
        assert!(!plan.attempts().is_empty());
    }

    #[test]
    fn one_direct_attempt_covers_quic_and_tcp_in_parallel() {
        let plan = DialPlan::for_peer(RelayAvailability::Unavailable);
        assert_eq!(plan.attempts(), &[Path::Direct]);
        assert_eq!(
            DIRECT_TRANSPORTS.len(),
            2,
            "QUIC and TCP are dialled together"
        );
    }
}
