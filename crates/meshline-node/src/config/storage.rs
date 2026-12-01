// SPDX-License-Identifier: GPL-3.0-or-later
//! `[storage]`：存储开关、容量与冗余参数（ADR-0013 §2、ADR-0005）。
//!
//! 冗余参数属于存储本身，因此和 `[relay]` 分开：`C-INC-1` 要求纯转发与纯存储都能单独存在。

use serde::Deserialize;

/// `[storage]`：存储开关、容量与冗余参数。
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StorageSection {
    /// 是否提供存储服务；与角色里的 `storage` 一致，校验层强制。
    #[serde(default)]
    pub enabled: bool,
    /// 可承接的容量，单位 GiB。
    #[serde(default)]
    pub capacity_gib: u64,
    /// 单个分片的上限，单位 MiB。
    #[serde(default = "sixteen")]
    pub max_shard_size_mib: u64,
    /// 期望的质押额；实际以链上为准。
    #[serde(default)]
    pub bond_coin: u64,
    /// 价格档位。
    #[serde(default = "standard")]
    pub price_class: String,
    /// 是否参与他人文件的修复（ADR-0005）。
    #[serde(default = "yes")]
    pub repair_participate: bool,
    /// 纠删码参数。
    #[serde(default)]
    pub erasure: ErasureSection,
}

impl Default for StorageSection {
    fn default() -> Self {
        Self {
            enabled: false,
            capacity_gib: 0,
            max_shard_size_mib: sixteen(),
            bond_coin: 0,
            price_class: standard(),
            repair_participate: true,
            erasure: ErasureSection::default(),
        }
    }
}

/// `[storage.erasure]`：ADR-0005 的档位表。
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ErasureSection {
    /// `auto` | `standard` | `hardened`。`auto` 按密文长度取档，忽略下面两项。
    #[serde(default = "auto_mode")]
    pub profile: String,
    /// 数据块数，仅 `profile = "auto"` 之外由档位表决定。
    #[serde(default = "ten")]
    pub data_blocks: u16,
    /// 校验块数。
    #[serde(default = "four")]
    pub parity_blocks: u16,
    /// 分片下限。
    #[serde(default = "min_shard")]
    pub shard_size_min: String,
    /// 分片上限。
    #[serde(default = "max_shard")]
    pub shard_size_max: String,
    /// 反亲和维度。
    #[serde(default = "anti_affinity")]
    pub anti_affinity: Vec<String>,
}

impl Default for ErasureSection {
    fn default() -> Self {
        Self {
            profile: auto_mode(),
            data_blocks: ten(),
            parity_blocks: four(),
            shard_size_min: min_shard(),
            shard_size_max: max_shard(),
            anti_affinity: anti_affinity(),
        }
    }
}

fn yes() -> bool {
    true
}

fn four() -> u16 {
    4
}

fn ten() -> u16 {
    10
}

fn sixteen() -> u64 {
    16
}

fn standard() -> String {
    "standard".to_owned()
}

fn min_shard() -> String {
    "64KiB".to_owned()
}

fn max_shard() -> String {
    "16MiB".to_owned()
}

fn anti_affinity() -> Vec<String> {
    ["node", "operator", "subnet", "asn"]
        .iter()
        .map(|dimension| (*dimension).to_owned())
        .collect()
}

fn auto_mode() -> String {
    "auto".to_owned()
}
