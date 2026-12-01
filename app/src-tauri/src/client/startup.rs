// SPDX-License-Identifier: GPL-3.0-or-later
//! 启动快照：角色、能力、节点状态，以及「这些数据到底从哪来」。
//!
//! 数据的来源是一个显式字段，不是界面的猜测：`node` 表示背后是一个真的 `meshline_node::Node`，
//! `stand-in` 表示整个后端是替身样本，`unavailable` 表示节点没起来。三种状态各自有一套界面文案，
//! 不存在「把样本当实时数据」的第四种。

use serde::Serialize;

use crate::client::errors::ClientApiErrorKind;

fn is_false(value: &bool) -> bool {
    !*value
}

/// 角色配置的来源：文件，或普通用户设备的默认值。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RoleOrigin {
    /// 从配置文件读到。
    File,
    /// 文件不存在，按 C-ROLE-3 以客户端角色启动。
    Default,
}

/// 数据来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Provenance {
    /// 真实节点。
    Node,
    /// 明确标注的内存替身实现。
    StandIn,
    /// 节点没有起来：界面显示原因，不显示任何会话数据。
    Unavailable,
}

/// 启动画面需要的角色信息。角色只能来自配置文件或默认值，没有命令行开关这条路。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleSnapshot {
    /// 已启用的角色，客户端始终在其中。
    pub roles: Vec<String>,
    /// 配置里声明的第一条公网地址（multiaddr）。
    pub public_address: Option<String>,
    /// 配置里的人类可读标签，只用于显示。
    pub profile_name: Option<String>,
    /// 角色取自哪个路径。
    pub source: String,
    /// 来源方式。
    pub origin: RoleOrigin,
}

/// 节点的运行状态。节点没起来时 `failure` 就是界面要显示的原因。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeStatus {
    /// 服务循环是否在跑。
    pub running: bool,
    /// 起不来时的原因原文。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<String>,
    /// 那条失败的类别。界面按类别分支（`vault-locked` 要问一次口令、`vault-tampered` 不是重输能
    /// 解决的），而不是去解析上面那段文案。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure_kind: Option<ClientApiErrorKind>,
    /// 锁着，而且这份目录里还没有 `vault.toml`：解锁时给的那句口令会**成为**它的口令。
    ///
    /// 界面据此让人确认一遍，而不是只输一次——升级上来的目录里，一个打错的字母就会把整份历史封在
    /// 一句没人知道的口令上。
    #[serde(skip_serializing_if = "is_false")]
    pub vault_setup: bool,
    /// 本端身份指纹（`MHL1-…`），便于线下核对。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity: Option<String>,
    /// 本端的通道标识。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node_id: Option<String>,
}

/// 启动快照。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Startup {
    /// 角色。
    pub role: RoleSnapshot,
    /// 编译进这份二进制的全部能力，与角色无关（C-ROLE-4）。
    pub capabilities: Vec<String>,
    /// 节点版本。
    pub node_version: String,
    /// 数据来源。
    pub provenance: Provenance,
    /// 节点状态。
    pub node: NodeStatus,
    /// 这条路径上仍然由替身顶着的部分，名字就是界面要显示的名字。
    pub stand_ins: Vec<String>,
}
