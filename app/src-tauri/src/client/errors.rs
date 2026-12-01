// SPDX-License-Identifier: GPL-3.0-or-later
//! ClientApi 的失败形状：类别、被拒绝的操作与给人看的说明。
//!
//! UI 只按类别给固定文案，不解析后端字符串。类别是封闭的，而且区分了三件不同的事：
//! - `node-unavailable`：节点没起来（配置读不出、密钥缺失、通道起不来）。界面必须显示它，不能显示空列表。
//! - `stand-in`：这条路径上顶着一个**有名字**的替身实现，界面把名字显示出来。
//! - `node-not-wired`：整个后端还是替身（`StandInClientApi`），写路径一律这样回答。

use serde::Serialize;

/// 失败的类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClientApiErrorKind {
    /// 这件事需要真实节点，而当前后端是替身。
    NodeNotWired,
    /// 节点没有起来。界面显示原因，绝不退回空会话列表。
    NodeUnavailable,
    /// 本端状态库锁着：这台机器没有 OS 密钥库条目，需要用户输一次口令。界面据此弹提示，
    /// 而不是把「锁着」显示成「数据坏了」。
    VaultLocked,
    /// 本端状态的密文被改过、被截断，或不是这段钥匙写的：**重输口令不会打开它**。界面据此停止
    /// 重试并要求人去看这个文件，而不是把「文件变了」显示成「口令又错了」。
    VaultTampered,
    /// 这条路径上顶着一个有名字的替身实现。
    StandIn,
    /// 外壳没提供后端（只在 UI 侧出现）。
    ShellUnavailable,
    /// 要求的对象不存在。
    NotFound,
    /// 角色配置文件读不出来或写错了。
    ConfigInvalid,
    /// 调用方给的参数不合法。
    InvalidRequest,
    /// 外壳内部的一次失败，没有比这更具体的类别。
    Internal,
}

/// 一次 ClientApi 调用的失败。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientApiError {
    /// 类别。
    pub kind: ClientApiErrorKind,
    /// 被拒绝的操作名。
    pub operation: String,
    /// 给人看的说明。
    pub detail: String,
    /// 顶着这条路径的替身实现的名字（只有 `stand-in` 类别带它）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stand_in: Option<String>,
}

impl ClientApiError {
    fn new(kind: ClientApiErrorKind, operation: &str, detail: String) -> Self {
        Self {
            kind,
            operation: operation.to_owned(),
            detail,
            stand_in: None,
        }
    }

    /// 「这件事需要真实节点」，替身实现不假装成功。
    #[must_use]
    pub fn not_wired(operation: &str, needs: &str) -> Self {
        Self::new(
            ClientApiErrorKind::NodeNotWired,
            operation,
            format!(
                "{operation} 需要真实节点：{needs}，由 meshline-node 负责，外壳里的替身实现不做假成功。"
            ),
        )
    }

    /// 节点没有起来。
    #[must_use]
    pub fn node_unavailable(operation: &str, detail: String) -> Self {
        Self::new(
            ClientApiErrorKind::NodeUnavailable,
            operation,
            format!("{operation} 没有可用的节点：{detail}"),
        )
    }

    /// 这条路径上顶着一个有名字的替身。名字进 `standIn` 字段，界面照它显示，不再自己编。
    #[must_use]
    pub fn stand_in(operation: &str, name: &str, why: &str) -> Self {
        Self {
            kind: ClientApiErrorKind::StandIn,
            operation: operation.to_owned(),
            detail: format!(
                "{operation} 暂时由替身实现 {name} 占位：{why}。这里不给出编造的数字。"
            ),
            stand_in: Some(name.to_owned()),
        }
    }

    /// 要求的对象不存在。
    #[must_use]
    pub fn not_found(operation: &str, what: &str) -> Self {
        Self::new(
            ClientApiErrorKind::NotFound,
            operation,
            format!("{operation} 找不到 {what}。"),
        )
    }

    /// 本端状态库要口令才能打开。
    #[must_use]
    pub fn vault_locked(operation: &str, detail: String) -> Self {
        Self::new(
            ClientApiErrorKind::VaultLocked,
            operation,
            format!("{operation} 需要解锁本端状态：{detail}"),
        )
    }

    /// 本端状态的文件变了。这不是口令问题：界面不能让人继续重输。
    #[must_use]
    pub fn vault_tampered(operation: &str, detail: String) -> Self {
        Self::new(
            ClientApiErrorKind::VaultTampered,
            operation,
            format!("{operation} 打不开本端状态：{detail}"),
        )
    }

    /// 调用参数不合法。
    #[must_use]
    pub fn invalid_request(operation: &str, detail: String) -> Self {
        Self::new(ClientApiErrorKind::InvalidRequest, operation, detail)
    }

    /// 角色配置读不出来。绝不退回一个猜出来的角色。
    #[must_use]
    pub fn config_invalid(detail: String) -> Self {
        Self::new(ClientApiErrorKind::ConfigInvalid, "startup", detail)
    }

    /// 外壳内部失败。
    #[must_use]
    pub fn internal(operation: &str, detail: String) -> Self {
        Self::new(ClientApiErrorKind::Internal, operation, detail)
    }
}
