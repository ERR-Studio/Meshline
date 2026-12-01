// SPDX-License-Identifier: GPL-3.0-or-later
//! 通道能力描述（规格「传输层」：每条链路有自己真实的传输特性）。
//!
//! 上层用这份描述决定分片大小、是否需要重传、以及把报文交给哪条链路；它不含任何经济参数
//! ——费率属于激励层，见规格 §9 第 1 项，本类型只有资源成本等级。

use crate::ChannelKind;

/// 链路是否保证送达。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reliability {
    /// 链路自身保证顺序与送达（TCP、QUIC 流）。
    Reliable,
    /// 链路可能丢帧，附上标称丢包率（千分比）。上层自行重传。
    BestEffort {
        /// 标称丢包率，单位为千分比。
        loss_permille: u16,
    },
}

/// 每次发送消耗的本端资源等级，只用于排序，不是计价。
///
/// 规格 §9 第 1 项把硬币经济留给 ADR，`C-INC-7` 禁止在代码里写死费率；这里因此只有
/// 相对等级，没有任何货币数值。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum CostClass {
    /// 本端几乎不耗电、不占带宽（近场、已建立的链路）。
    Free,
    /// 常规耗电与带宽。
    Nominal,
    /// 明显昂贵：硬件射频长时间工作或按流量计费的链路上行。
    Expensive,
}

/// 链路在什么条件下可用。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Availability {
    /// 节点运行期间始终可用（只要网络栈就绪）。
    Continuous,
    /// 只有对端处在物理范围内时才可用（蓝牙、Wi-Fi Direct）。
    InRange,
    /// 占空比受限：只在稀疏的窗口内收发（LoRa 等远距低速链路）。
    DutyCycled,
}

/// 一条通道的真实传输特性。
///
/// 数值来自链路的规格而非实测，含义是量级估计，用于选址与分片，不作为 SLA。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Capability {
    /// 链路的通道种类。
    pub kind: ChannelKind,
    /// 单帧可承载的最大字节数；上层必须在这之上分片。
    pub mtu: usize,
    /// 是否保证送达。
    pub reliability: Reliability,
    /// 相对资源成本。
    pub cost: CostClass,
    /// 可用条件。
    pub availability: Availability,
    /// 标称带宽，单位为比特每秒。
    pub bandwidth_bps: u64,
    /// 标称往返时延，单位为毫秒。
    pub rtt_millis: u32,
}

impl Capability {
    /// 本链路是否以「能访问互联网」为前提。直接取自通道种类，避免两处各写一份。
    #[must_use]
    pub const fn requires_internet(self) -> bool {
        self.kind.requires_internet()
    }

    /// 是否为尽力而为链路。
    #[must_use]
    pub const fn is_lossy(self) -> bool {
        matches!(self.reliability, Reliability::BestEffort { .. })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn capacity(kind: ChannelKind, mtu: usize) -> Capability {
        Capability {
            kind,
            mtu,
            reliability: Reliability::BestEffort { loss_permille: 10 },
            cost: CostClass::Free,
            availability: Availability::InRange,
            bandwidth_bps: 1_000_000,
            rtt_millis: 40,
        }
    }

    #[test]
    fn local_link_capabilities_never_need_the_internet() {
        for kind in [
            ChannelKind::Bluetooth,
            ChannelKind::WifiDirect,
            ChannelKind::Lora,
        ] {
            let capability = capacity(kind, 200);
            assert!(!capability.requires_internet(), "{kind:?}");
            assert!(capability.is_lossy());
        }
        assert!(capacity(ChannelKind::Internet, 65_536).requires_internet());
    }

    #[test]
    fn cost_classes_are_ordered() {
        assert!(CostClass::Free < CostClass::Nominal);
        assert!(CostClass::Nominal < CostClass::Expensive);
    }
}
