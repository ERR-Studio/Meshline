// SPDX-License-Identifier: GPL-3.0-or-later
//! 发现层的唯一接线点：把本端已有的那条通道交给发现，不另起 swarm。
//!
//! 一个进程里只能有一个 libp2p 身份（ADR-0012 的种子约定）。节点起通道、用它收发消息，然后把同
//! 一个句柄交给发现，于是发现与消息层共用一条 swarm、一个身份、一张路由表。这里的函数体是整段
//! 发现接线的**唯一**落点：`start.rs` 只调用它一次。
//!
//! 入网阶段（[`DiscoveryPlan`]）仍然描述「这次入网要走哪几步」：bootstrap 列表可能缺席，DHT 阶段
//! 永远在。`join` 报告的是**这一次**走了几步，而 `joined == false` 不是启动失败——没有对端照样运行，
//! 这正是 `C-DISC-3`。

use std::sync::Arc;

use meshline_discovery::{Discovery, DiscoveryPlan, JoinReport, LookupPolicy};
use meshline_internet::InternetChannel;

use crate::config::NodeConfig;
use crate::error::NodeError;
use crate::node::{PEER_BUDGET, genesis, now_ms};

/// 起发现层，交给节点。
///
/// # Errors
///
/// 创世材料校验不过、通道没有启用 DHT，或入网过程本身失败时返回错误。
pub(crate) async fn start(
    config: &NodeConfig,
    swarm: Arc<InternetChannel>,
) -> Result<(Discovery, DiscoveryPlan, JoinReport), NodeError> {
    let chain = genesis::artifact(config.network.genesis.as_deref())?.chain()?;
    // 发现层的时钟是 Unix **秒**：条目里的 `added_at` 与名册里的 `seen_at` 都是秒。把
    // `now_ms()` 原样交进去，`now - added_at` 会被算成几千年，列表里每一条都被判成过期（180 天
    // 没重签），于是节点永远只拿得到空列表。
    let now = now_ms() / 1000;
    let plan = DiscoveryPlan::for_join(!chain.entries(now).is_empty());
    let mut discovery = Discovery::attach(swarm, chain, LookupPolicy::default()).map_err(|_| {
        NodeError::Malformed {
            what: "the transport channel has no DHT handle",
        }
    })?;
    let report = discovery
        .join(now, PEER_BUDGET)
        .await
        .map_err(|_| NodeError::Malformed {
            what: "joining discovery failed",
        })?;
    Ok((discovery, plan, report))
}

/// 启动时公告这次入网走了哪几步。
#[must_use]
pub(crate) fn announcement(plan: &DiscoveryPlan, report: &JoinReport) -> String {
    let stages: Vec<String> = plan
        .stages()
        .iter()
        .map(|stage| format!("{stage:?}"))
        .collect();
    format!(
        "discovery: stages [{}], bootstrap entries {}, peers {}, seeds {}",
        stages.join(", "),
        report.bootstrap_entries,
        report.bootstrap_peers,
        report.seed_peers
    )
}
