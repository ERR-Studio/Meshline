// SPDX-License-Identifier: GPL-3.0-or-later
//! 三条本地链路的真实传输特性（规格「传输层」：每种链路有各自的 mtu、时延、丢包与带宽）。
//!
//! 数值取自各链路的规格书量级，不是本仓库实测，也不作为 SLA：它们决定分片大小与选路顺序，
//! 改动这里等于改动上层行为，所以集中在一个文件里，并逐项写清来源。

use meshline_transport::{Availability, Capability, ChannelKind, CostClass, Reliability};

use crate::LinkKind;

/// 一条本地链路的特性档。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LinkProfile {
    /// 通道种类。
    pub kind: ChannelKind,
    /// 单帧上限，单位字节。
    pub mtu: usize,
    /// 标称带宽，单位比特每秒。
    pub bandwidth_bps: u64,
    /// 标称往返时延，单位毫秒。
    pub rtt_millis: u32,
    /// 标称丢包率，单位千分比。
    pub loss_permille: u16,
    /// 可用条件。
    pub availability: Availability,
}

impl LinkProfile {
    /// 按链路种类取特性档。
    #[must_use]
    pub const fn of(kind: LinkKind) -> Self {
        match kind {
            LinkKind::Bluetooth => Self::bluetooth(),
            LinkKind::WifiDirect => Self::wifi_direct(),
            LinkKind::Lora => Self::lora(),
        }
    }

    /// 蓝牙低功耗（BLE 5，GATT 通知承载）。
    ///
    /// 依据：ATT MTU 247 减去 3 字节通知头 = 244；2M PHY 标称 2 Mbps 减去协议开销后
    /// 实际 1 Mbps 量级；连接间隔下限 7.5 ms，端到端往返取 50 ms 量级。
    #[must_use]
    pub const fn bluetooth() -> Self {
        Self {
            kind: ChannelKind::Bluetooth,
            mtu: 244,
            bandwidth_bps: 1_000_000,
            rtt_millis: 50,
            loss_permille: 5,
            availability: Availability::InRange,
        }
    }

    /// Wi-Fi Direct（Wi-Fi P2P，单跳 IP 链路）。
    ///
    /// 依据：以太网级 MTU 1500；802.11ac 单流实测 50–200 Mbps，取 100 Mbps；
    /// 单跳往返 10 ms 量级；无线信道标称误帧率千分之一，向上层表现为千分之一的丢包。
    #[must_use]
    pub const fn wifi_direct() -> Self {
        Self {
            kind: ChannelKind::WifiDirect,
            mtu: 1500,
            bandwidth_bps: 100_000_000,
            rtt_millis: 10,
            loss_permille: 1,
            availability: Availability::InRange,
        }
    }

    /// LoRa（LoRaWAN 125 kHz 带宽、SF7–SF12）。
    ///
    /// 依据：SF12 下应用层最大载荷 51 字节；SF7 标称码率 5.47 kbps，取该值作上限；
    /// 单帧空中时间在 0.1–2 s 之间，因此往返按 2 s 量级；远距低速链路按 5% 丢包建模。
    #[must_use]
    pub const fn lora() -> Self {
        Self {
            kind: ChannelKind::Lora,
            mtu: 51,
            bandwidth_bps: 5_470,
            rtt_millis: 2_000,
            loss_permille: 50,
            availability: Availability::DutyCycled,
        }
    }

    /// 该链路的能力描述。
    #[must_use]
    pub const fn capability(self) -> Capability {
        Capability {
            kind: self.kind,
            mtu: self.mtu,
            // 三条链路都不保证送达：BLE 与 Wi-Fi Direct 的信道本身会丢帧，LoRa 更是尽力而为。
            reliability: Reliability::BestEffort {
                loss_permille: self.loss_permille,
            },
            // 近场链路不消耗流量资费，但这只是资源成本等级，与硬币计价无关（`C-INC-7`）。
            cost: CostClass::Free,
            availability: self.availability,
            bandwidth_bps: self.bandwidth_bps,
            rtt_millis: self.rtt_millis,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_profile_is_offline_capable_and_lossy() {
        for profile in [
            LinkProfile::bluetooth(),
            LinkProfile::wifi_direct(),
            LinkProfile::lora(),
        ] {
            assert!(!profile.capability().requires_internet());
            assert!(profile.capability().is_lossy());
        }
    }

    #[test]
    fn profiles_are_ordered_by_bandwidth_and_mtu_as_the_links_are() {
        let bluetooth = LinkProfile::bluetooth();
        let wifi = LinkProfile::wifi_direct();
        let lora = LinkProfile::lora();
        assert!(wifi.mtu > bluetooth.mtu && bluetooth.mtu > lora.mtu);
        assert!(wifi.bandwidth_bps > bluetooth.bandwidth_bps);
        assert!(bluetooth.bandwidth_bps > lora.bandwidth_bps);
        assert!(lora.rtt_millis > bluetooth.rtt_millis);
    }

    #[test]
    fn profiles_match_their_link_kinds() {
        for kind in LinkKind::ALL {
            let profile = LinkProfile::of(kind);
            assert_eq!(profile.kind, kind.channel_kind());
        }
    }
}
