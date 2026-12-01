// SPDX-License-Identifier: GPL-3.0-or-later
//! `[chain]`、`[metadata]`、`[limits]` 与 `[admin]`（ADR-0013 §2、ADR-0008、ADR-0009）。
//!
//! 这四段今天只被解析与校验：链条客户端（P6）与元数据策略的实现落在各自线程，节点不替它们
//! 记默认值，也不假装已经生效。解析它们是为了让 ADR-0013 的完整 schema 都能写进配置文件。

use serde::Deserialize;

/// `[chain]`：链客户端（ADR-0008）。
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChainSection {
    /// 远端 RPC 端点；留空表示只用嵌入式轻客户端。
    #[serde(default)]
    pub rpc_endpoints: Vec<String>,
    /// 是否使用嵌入式轻客户端。
    #[serde(default = "yes")]
    pub light_client: bool,
    /// 链的网络标识。
    #[serde(default = "mainnet")]
    pub network_id: String,
    /// 提交路径：`relay` | `direct`（ADR-0009 第 5 节）。
    #[serde(default = "relay_submit")]
    pub submit_via: String,
    /// 链参数的缓存时长。
    #[serde(default = "six_hours")]
    pub param_cache: String,
}

impl Default for ChainSection {
    fn default() -> Self {
        Self {
            rpc_endpoints: Vec::new(),
            light_client: yes(),
            network_id: mainnet(),
            submit_via: relay_submit(),
            param_cache: six_hours(),
        }
    }
}

/// `[metadata]`：元数据保护（ADR-0009）。
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MetadataSection {
    /// 信箱的诱饵数量。
    #[serde(default = "seven")]
    pub mailbox_decoys: u8,
    /// 封装桶的尺寸档位，单位 KiB。
    #[serde(default = "size_classes")]
    pub size_classes_kib: Vec<u64>,
    /// 时间戳粗化粒度。
    #[serde(default = "one_hour")]
    pub timestamp_bucket: String,
    /// 信封跳数：1 | 2 | 3。
    #[serde(default = "two")]
    pub hop_count: u8,
    /// 掩护流量：`auto` | `always` | `never`。
    #[serde(default = "auto_mode")]
    pub cover_traffic: String,
}

impl Default for MetadataSection {
    fn default() -> Self {
        Self {
            mailbox_decoys: seven(),
            size_classes_kib: size_classes(),
            timestamp_bucket: one_hour(),
            hop_count: two(),
            cover_traffic: auto_mode(),
        }
    }
}

/// `[limits]`：资源上限。
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LimitsSection {
    /// 同时保活的 peer 上限。
    #[serde(default = "four_hundred")]
    pub max_peers: u32,
    /// 排队待发消息上限。
    #[serde(default = "five_thousand")]
    pub max_queued_messages: u32,
    /// 每小时入站流量上限，单位 MiB。
    #[serde(default = "two_thousand")]
    pub max_rx_mib_per_hour: u64,
    /// 同时订阅的 Channel 上限。
    #[serde(default = "fifty_thousand")]
    pub max_channel_subs: u32,
}

impl Default for LimitsSection {
    fn default() -> Self {
        Self {
            max_peers: four_hundred(),
            max_queued_messages: five_thousand(),
            max_rx_mib_per_hour: two_thousand(),
            max_channel_subs: fifty_thousand(),
        }
    }
}

/// `[admin]`：本地管理接口。空字符串表示关闭。
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdminSection {
    /// 管理 RPC 的绑定地址；`127.0.0.1:0` 表示关闭。
    #[serde(default = "local_rpc")]
    pub rpc_bind: String,
    /// 指标绑定地址；空表示关闭。
    #[serde(default)]
    pub metrics_bind: String,
}

impl Default for AdminSection {
    fn default() -> Self {
        Self {
            rpc_bind: local_rpc(),
            metrics_bind: String::new(),
        }
    }
}

fn yes() -> bool {
    true
}

fn two() -> u8 {
    2
}

fn seven() -> u8 {
    7
}

fn mainnet() -> String {
    "meshline-mainnet".to_owned()
}

fn relay_submit() -> String {
    "relay".to_owned()
}

fn six_hours() -> String {
    "6h".to_owned()
}

fn one_hour() -> String {
    "1h".to_owned()
}

fn auto_mode() -> String {
    "auto".to_owned()
}

fn size_classes() -> Vec<u64> {
    vec![1, 4, 16, 64, 256, 1024, 4096]
}

fn four_hundred() -> u32 {
    400
}

fn five_thousand() -> u32 {
    5_000
}

fn two_thousand() -> u64 {
    2_048
}

fn fifty_thousand() -> u32 {
    50_000
}

fn local_rpc() -> String {
    "127.0.0.1:0".to_owned()
}
