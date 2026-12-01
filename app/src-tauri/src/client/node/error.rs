// SPDX-License-Identifier: GPL-3.0-or-later
//! 节点的失败 → 外壳的失败。类别只按「界面该怎么说明」分，不吞掉节点给的原文。

use meshline_node::NodeError;

use crate::client::errors::ClientApiError;

/// 一次节点调用的失败。
pub(super) fn node_failure(operation: &str, error: &NodeError) -> ClientApiError {
    match error {
        NodeError::UnknownContact { identity } => {
            ClientApiError::not_found(operation, &format!("联系人 {identity}"))
        }
        NodeError::UnknownChannel { channel } => {
            ClientApiError::not_found(operation, &format!("频道 {channel}"))
        }
        // 对端给的材料不合法：是这一次交换的问题，不是节点坏了。
        NodeError::Contact { reason } => ClientApiError::invalid_request(operation, reason.clone()),
        NodeError::Malformed { what } => {
            ClientApiError::invalid_request(operation, (*what).to_owned())
        }
        NodeError::Config(_) => ClientApiError::config_invalid(error.to_string()),
        other => ClientApiError::internal(operation, other.to_string()),
    }
}

/// 节点起不来。这条错误必须点名欠的是什么：缺密钥时要直接告诉界面去跑 `init-keystore`。
pub(super) fn start_failure(error: &NodeError) -> ClientApiError {
    let hint = match error {
        NodeError::Keystore(_) => {
            "（密钥文件缺失或不安全；先用 `meshline init-keystore --config <file>` 建一份）"
        }
        NodeError::Unsupported { .. } => "（这份配置要求的能力在这个二进制里还没接通）",
        _ => "",
    };
    ClientApiError::node_unavailable("startup", format!("{error}{hint}"))
}
