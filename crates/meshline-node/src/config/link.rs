// SPDX-License-Identifier: GPL-3.0-or-later
//! 本地链路段：蓝牙、Wi-Fi Direct、LoRa（ADR-0013 §2）。
//!
//! 三段都只有解析与校验：真实 OS 绑定还没实现，所以在配置里启用它们会让节点在启动时明确失败
//! （`C-LINK-4` 的链路种类先于实现存在，但节点不假装它们在跑）。

use serde::Deserialize;

/// `[transport.bluetooth]`。
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BluetoothSection {
    /// 是否启用。真实 OS 绑定尚未落地，启用它会在启动时明确报出这条欠账。
    #[serde(default)]
    pub enabled: bool,
    /// 服务标识。
    #[serde(default = "default_service_id")]
    pub service_id: String,
    /// 分片上限，单位字节。
    #[serde(default = "default_mtu")]
    pub mtu: usize,
}

impl Default for BluetoothSection {
    fn default() -> Self {
        Self {
            enabled: false,
            service_id: default_service_id(),
            mtu: default_mtu(),
        }
    }
}

/// `[transport.wifidirect]`。
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WifiDirectSection {
    /// 是否启用。真实 OS 绑定尚未落地，启用它会在启动时明确报出这条欠账。
    #[serde(default)]
    pub enabled: bool,
    /// 谁做组主：`auto` | `always` | `never`。
    #[serde(default = "auto_owner")]
    pub group_owner: String,
    /// 服务集名称前缀。
    #[serde(default = "default_ssid_prefix")]
    pub ssid_prefix: String,
}

impl Default for WifiDirectSection {
    fn default() -> Self {
        Self {
            enabled: false,
            group_owner: auto_owner(),
            ssid_prefix: default_ssid_prefix(),
        }
    }
}

/// `[transport.lora]`。
///
/// 频段是浮点数，因此这一段只实现 `PartialEq`。
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoraSection {
    /// 是否启用。真实 OS 绑定尚未落地，启用它会在启动时明确报出这条欠账。
    #[serde(default)]
    pub enabled: bool,
    /// 串口设备。
    #[serde(default = "default_lora_device")]
    pub device: String,
    /// 频段，单位 MHz。
    #[serde(default = "default_freq_mhz")]
    pub freq_mhz: f64,
    /// 带宽。
    #[serde(default = "default_bandwidth")]
    pub bandwidth: String,
    /// 扩频因子 SF7–SF12。
    #[serde(default = "default_spread")]
    pub spread: u8,
    /// 网络标识。
    #[serde(default)]
    pub mesh_id: u32,
}

impl Default for LoraSection {
    fn default() -> Self {
        Self {
            enabled: false,
            device: default_lora_device(),
            freq_mhz: default_freq_mhz(),
            bandwidth: default_bandwidth(),
            spread: default_spread(),
            mesh_id: 0,
        }
    }
}

fn default_service_id() -> String {
    "6d657368-6c69-6e65-2d6c-696e6b0000".to_owned()
}

fn default_mtu() -> usize {
    512
}

fn auto_owner() -> String {
    "auto".to_owned()
}

fn default_ssid_prefix() -> String {
    "meshline-".to_owned()
}

fn default_lora_device() -> String {
    "/dev/ttyUSB0".to_owned()
}

fn default_freq_mhz() -> f64 {
    868.0
}

fn default_bandwidth() -> String {
    "125kHz".to_owned()
}

fn default_spread() -> u8 {
    9
}
