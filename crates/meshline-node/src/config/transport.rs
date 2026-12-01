// SPDX-License-Identifier: GPL-3.0-or-later
//! `[transport]`：可插拔通道的启用开关与各自的参数（ADR-0013 §2、`C-LINK-1`）。
//!
//! 角色不决定通道是否**编译进来**（`C-ROLE-4`），只决定启动时装配哪几条。

use serde::Deserialize;

use crate::config::link::{BluetoothSection, LoraSection, WifiDirectSection};

/// 传输段。
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransportSection {
    /// 启用的通道种类；装配顺序与这里无关，始终是互联网在前、本地链路在后。
    #[serde(default = "all_channels")]
    pub enabled: Vec<ChannelName>,
    /// 互联网通道。
    #[serde(default)]
    pub internet: InternetSection,
    /// 蓝牙。
    #[serde(default)]
    pub bluetooth: BluetoothSection,
    /// Wi-Fi Direct。
    #[serde(default)]
    pub wifidirect: WifiDirectSection,
    /// LoRa。
    #[serde(default)]
    pub lora: LoraSection,
}

impl Default for TransportSection {
    fn default() -> Self {
        Self {
            enabled: all_channels(),
            internet: InternetSection::default(),
            bluetooth: BluetoothSection::default(),
            wifidirect: WifiDirectSection::default(),
            lora: LoraSection::default(),
        }
    }
}

/// 配置文件里的通道名。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChannelName {
    /// 互联网（打洞直连 + 可选的中继回退）。
    Internet,
    /// 蓝牙。
    Bluetooth,
    /// Wi-Fi Direct。
    WifiDirect,
    /// LoRa。
    Lora,
}

impl From<ChannelName> for meshline_transport::ChannelKind {
    fn from(name: ChannelName) -> Self {
        match name {
            ChannelName::Internet => Self::Internet,
            ChannelName::Bluetooth => Self::Bluetooth,
            ChannelName::WifiDirect => Self::WifiDirect,
            ChannelName::Lora => Self::Lora,
        }
    }
}

/// `[transport.internet]`。
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InternetSection {
    /// TCP。
    #[serde(default)]
    pub tcp: TcpSection,
    /// QUIC。
    #[serde(default)]
    pub quic: QuicSection,
    /// 移动端优先用 QUIC；桌面端没有按键读取它。
    #[serde(default = "yes")]
    pub prefer_quic_on_mobile: bool,
}

impl Default for InternetSection {
    fn default() -> Self {
        Self {
            tcp: TcpSection::default(),
            quic: QuicSection::default(),
            prefer_quic_on_mobile: true,
        }
    }
}

/// `[transport.internet.tcp]`。
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TcpSection {
    /// 是否监听 TCP。
    #[serde(default = "yes")]
    pub enabled: bool,
    /// 监听端口；0 表示由操作系统挑一个。
    #[serde(default = "default_port")]
    pub port: u16,
}

impl Default for TcpSection {
    fn default() -> Self {
        Self {
            enabled: true,
            port: default_port(),
        }
    }
}

/// `[transport.internet.quic]`。
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuicSection {
    /// 是否监听 QUIC。
    #[serde(default = "yes")]
    pub enabled: bool,
    /// 监听端口；0 表示由操作系统挑一个。
    #[serde(default = "default_port")]
    pub port: u16,
    /// 空闲保活间隔。
    #[serde(default = "thirty_seconds")]
    pub keepalive: String,
}

impl Default for QuicSection {
    fn default() -> Self {
        Self {
            enabled: true,
            port: default_port(),
            keepalive: thirty_seconds(),
        }
    }
}

/// 默认只启用互联网通道。
///
/// ADR-0013 的示例里蓝牙与 Wi-Fi Direct 也在列表中，但它们的 OS 绑定尚未实现，而节点遇到未接线的
/// 链路会拒绝启动；默认值必须是**能起来**的那一组，否则省略 `[transport]` 的合法配置反而起不来。
fn all_channels() -> Vec<ChannelName> {
    vec![ChannelName::Internet]
}

fn yes() -> bool {
    true
}

fn default_port() -> u16 {
    4001
}

fn thirty_seconds() -> String {
    "30s".to_owned()
}
