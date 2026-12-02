// SPDX-License-Identifier: GPL-3.0-or-later
//! 节点的失败 → 外壳的失败。类别只按「界面该怎么说明」分，不吞掉节点给的原文。

use meshline_node::NodeError;
use meshline_node::keystore::KeystoreError;
use meshline_node::vault::VaultError;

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

/// 本端状态库没有解锁。`WrongPassphrase` 必须和「文件坏了」分开：前者要再问一次口令。
pub(super) fn vault_failure(operation: &str, error: &VaultError) -> ClientApiError {
    match error {
        // 文件被改过：这不是能靠重输口令过去的那一关，界面的提示也不一样。
        VaultError::Tampered { .. } => ClientApiError::vault_tampered(operation, error.to_string()),
        VaultError::PassphraseRequired { .. }
        | VaultError::WrongPassphrase { .. }
        | VaultError::KeyMissing { .. } => {
            ClientApiError::vault_locked(operation, error.to_string())
        }
        other => ClientApiError::internal(operation, other.to_string()),
    }
}

/// 节点起不来。这条错误必须点名欠的是什么：缺密钥时要直接告诉界面去跑 `init-keystore`。
pub(super) fn start_failure(error: &NodeError) -> ClientApiError {
    // 锁着的状态库不是「节点坏了」：界面要问一次口令，而这两件事在界面上是两种不同的提示。
    if let NodeError::Vault(vault_error) = error {
        return vault_failure("startup", vault_error);
    }
    // 身份文件本身是密文，所以「它被改过」藏在 keystore 那一层里。这一条必须按「文件变了」报：
    // 落到下面的 `Keystore` 分支会让人去跑 init-keystore，而那只会把已有的状态锁得更死。
    if let NodeError::Keystore(KeystoreError::Vault(vault_error)) = error {
        return vault_failure("startup", vault_error);
    }
    let hint = match error {
        NodeError::Keystore(_) => {
            "（密钥文件缺失或不安全。外壳在第一次解锁时会自己造一份；命令行等价物是 `meshline-node init-keystore --config <file>`）"
        }
        NodeError::Unsupported { .. } => "（这份配置要求的能力在这个二进制里还没接通）",
        _ => "",
    };
    ClientApiError::node_unavailable("startup", format!("{error}{hint}"))
}
