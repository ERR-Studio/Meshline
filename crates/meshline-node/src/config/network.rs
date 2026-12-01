// SPDX-License-Identifier: GPL-3.0-or-later
//! `[network]` 与 `[network.nat]`：对外地址声明与打洞时序（ADR-0013 §2、ADR-0004）。

use serde::Deserialize;

/// 网络段。
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NetworkSection {
    /// 对外声明的地址（multiaddr 字符串）。本端同时在这些地址上监听。
    #[serde(default)]
    pub public_addresses: Vec<String>,
    /// 是否向 DHT 声明上面的地址。
    #[serde(default = "yes")]
    pub announce_external: bool,
    /// 观测到地址的保持时长；尚未接线的发现层会用到它。
    #[serde(default = "six_hours")]
    pub observed_addr_ttl: String,
    /// 网络创世材料（整个网络共用，不是每台节点各填一份）。
    ///
    /// 不给就用随二进制发布的那份（当前是测试网材料）；给了就读这个文件，用于别的网络。
    #[serde(default)]
    pub genesis: Option<std::path::PathBuf>,
    /// 打洞参数。
    #[serde(default)]
    pub nat: NatSection,
}

impl Default for NetworkSection {
    fn default() -> Self {
        Self {
            public_addresses: Vec::new(),
            announce_external: yes(),
            observed_addr_ttl: six_hours(),
            genesis: None,
            nat: NatSection::default(),
        }
    }
}

/// `[network.nat]`：ADR-0004 的三个数值。这里没有 `relay_only`：`C-NET-1` 不允许跳过直连。
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NatSection {
    /// 是否尝试直连打洞。
    #[serde(default = "yes")]
    pub enabled: bool,
    /// 直连拨号超时，单位毫秒（回退触发条件一）。
    #[serde(default = "eight_seconds")]
    pub direct_timeout_ms: u64,
    /// 连续多少次打洞失败后回退到中继（触发条件二）。
    #[serde(default = "two")]
    pub max_punch_attempts: u8,
    /// 已经在用中继时，后台重新探测直连的间隔。
    #[serde(default = "ten_minutes")]
    pub probe_interval: String,
}

impl Default for NatSection {
    fn default() -> Self {
        Self {
            enabled: true,
            direct_timeout_ms: eight_seconds(),
            max_punch_attempts: two(),
            probe_interval: ten_minutes(),
        }
    }
}

fn yes() -> bool {
    true
}

fn two() -> u8 {
    2
}

fn eight_seconds() -> u64 {
    8_000
}

fn six_hours() -> String {
    "6h".to_owned()
}

fn ten_minutes() -> String {
    "10m".to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::NodeConfig;

    #[test]
    fn the_network_section_defaults_match_adr_0004() {
        let section = NetworkSection::default();
        assert!(section.public_addresses.is_empty());
        assert!(section.announce_external);
        assert_eq!(section.nat.direct_timeout_ms, 8_000);
        assert_eq!(section.nat.max_punch_attempts, 2);
        assert_eq!(section.nat.probe_interval, "10m");
    }

    #[test]
    fn an_omitted_network_section_uses_the_defaults() {
        let text = r#"
schema_version = 1
[node]
roles = ["client"]
data_dir = "/var/lib/meshline"
"#;
        let config: NodeConfig = toml::from_str(text).expect("network is optional");
        assert_eq!(config.network, NetworkSection::default());
        assert!(config.network.nat.enabled);
    }
}
