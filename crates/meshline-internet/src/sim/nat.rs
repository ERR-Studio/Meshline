// SPDX-License-Identifier: GPL-3.0-or-later
//! NAT 行为档与模型用的固定耗时。
//!
//! 这些数字是**模型参数**，不是实测值，也不是 ADR 决定的参数：它们只让「第几秒回退」这类断言
//! 有一个确定的坐标系。策略数字（8 s、2 次、10 分钟）在 [`crate::policy`]，不在本文件。

use std::time::Duration;

/// 一次打洞成功的耗时。
pub const PUNCH_LATENCY: Duration = Duration::from_millis(120);

/// 一次 DCUtR 打洞失败的耗时。
pub const HOLE_PUNCH_FAILURE_LATENCY: Duration = Duration::from_millis(150);

/// 经中继建立连接的耗时。
pub const RELAY_LATENCY: Duration = Duration::from_millis(40);

/// 发现本端处于对称 NAT 的耗时。
pub const SYMMETRY_DETECTION: Duration = Duration::from_millis(20);

/// 一台对端所在网络的 NAT 行为。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NatProfile {
    /// 全锥形：一旦打过一次洞，任何对端都能进来。
    FullCone,
    /// 端口受限：给见过的地址放行，双方都得先打洞。
    PortRestricted,
    /// 对称：每个目的地址分配新端口，打洞从原理上不可靠。
    Symmetric,
    /// 入站全部丢弃且不回应，直连只能等到超时。
    Blocking,
}
