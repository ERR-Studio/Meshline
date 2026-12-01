//! 发现层的唯一接线点。
//!
//! 节点今天只决定入网阶段，还没有起发现层：`meshline-discovery` 的 `Discovery` 会自己造一条
//! `InternetChannel` 并独占它，直接接上去会让一个进程里出现两条 swarm、两个节点标识——那违反
//! 「一个节点一个身份」。等它给出「接受一条已有通道」的构造入口，这里换成那一次调用即可：通道与
//! 传输种子已经在参数里，`start.rs` 只有这一个调用点。

use std::sync::Arc;

use meshline_discovery::DiscoveryPlan;

use crate::config::NodeConfig;
use crate::error::NodeError;
use meshline_internet::InternetChannel;

use crate::wire::ObservedChannel;

/// 起发现层，交给节点。
///
/// `channel` 是本端唯一那条互联网通道，`transport_seed` 是密钥文件里的传输种子——发现层的记录键
/// 由它派生，所以两者必须是同一份身份，不能另起一份。
///
/// # Errors
///
/// 发现层拒绝这份配置或起不来时返回错误。今天的实现只是读配置，不会失败。
pub(crate) async fn start(
    config: &NodeConfig,
    _channel: &Arc<ObservedChannel<InternetChannel>>,
    _transport_seed: &[u8; 32],
) -> Result<DiscoveryPlan, NodeError> {
    Ok(DiscoveryPlan::for_join(config.bootstrap.available()))
}

/// 启动时公告本端的入网阶段。
#[must_use]
pub(crate) fn announcement(plan: &DiscoveryPlan) -> String {
    let stages: Vec<String> = plan
        .stages()
        .iter()
        .map(|stage| format!("{stage:?}"))
        .collect();
    let pending = if plan.uses_dht() {
        "; the DHT stage is pending ADR-0012"
    } else {
        ""
    };
    format!("discovery: stages [{}]{pending}", stages.join(", "))
}
