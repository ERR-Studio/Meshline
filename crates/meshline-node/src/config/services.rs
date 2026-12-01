// SPDX-License-Identifier: GPL-3.0-or-later
//! `[bootstrap]` 与 `[relay]` 两段（ADR-0013 §2、ADR-0012、`C-INC-1`）。
//!
//! 中继与存储是两个独立开关：`C-INC-1` 要求纯转发节点与纯存储节点都能单独存在，所以两段
//! 互不引用，也都不隐含对方。

use serde::Deserialize;

/// `[bootstrap]`：发现引导（ADR-0012）。
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BootstrapSection {
    /// `auto` | `custom` | `off`。
    #[serde(default = "auto_mode")]
    pub mode: String,
    /// `mode = "custom"` 时的引导节点列表。
    #[serde(default)]
    pub custom: Vec<String>,
    /// 是否对外提供引导。角色含 `bootstrap` 时必须为 true，校验层强制这条一致性。
    #[serde(default)]
    pub serve: bool,
}

impl Default for BootstrapSection {
    fn default() -> Self {
        Self {
            mode: auto_mode(),
            custom: Vec::new(),
            serve: false,
        }
    }
}

impl BootstrapSection {
    /// 引导列表是否可用：`off` 时为假，`custom` 时必须列出至少一个节点。
    #[must_use]
    pub fn available(&self) -> bool {
        match self.mode.as_str() {
            "off" => false,
            "custom" => !self.custom.is_empty(),
            _ => true,
        }
    }
}

fn auto_mode() -> String {
    "auto".to_owned()
}

/// `[relay]`：中继开关与配额。
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RelaySection {
    /// 是否提供中继服务；与角色里的 `relay` 一致，校验层强制。
    #[serde(default)]
    pub enabled: bool,
    /// 同时承载的 circuit 上限。
    #[serde(default = "sixty_four")]
    pub max_circuits: u32,
    /// 单个对端可占用的 circuit 上限。
    #[serde(default = "two")]
    pub per_peer_circuits: u32,
    /// 带宽上限，单位 Mbit/s。
    #[serde(default = "fifty")]
    pub max_bandwidth_mbit: u32,
    /// 价格档位，取值由链上参数决定（`C-INC-7`：费率不写进代码）。
    #[serde(default = "standard")]
    pub price_class: String,
    /// 期望的质押额；实际以链上为准（ADR-0013 §后果）。
    #[serde(default)]
    pub bond_coin: u64,
}

impl Default for RelaySection {
    fn default() -> Self {
        Self {
            enabled: false,
            max_circuits: sixty_four(),
            per_peer_circuits: two(),
            max_bandwidth_mbit: fifty(),
            price_class: standard(),
            bond_coin: 0,
        }
    }
}

fn two() -> u32 {
    2
}

fn sixty_four() -> u32 {
    64
}

fn fifty() -> u32 {
    50
}

fn standard() -> String {
    "standard".to_owned()
}
