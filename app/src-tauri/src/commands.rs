//! Tauri 命令层：每个命令都是一次 [`ClientApi`] 调用，这里不做业务判断，也不吞错误。
//!
//! 命令名与参数名要和 `ui/src/api/tauriClient.ts` 对齐；Tauri 会把前端的 `conversationId`
//! 映射到这里的 `conversation_id`。

use std::sync::Arc;

use tauri::State;

use crate::client::api::{ClientApi, ClientApiError};
use crate::client::types::{
    CoinBalance, ContactView, ConversationView, ExchangeMode, MessageView, Startup,
};

/// 外壳持有的后端句柄。整个进程只有一个实现，UI 只能通过命令层碰到它。
pub struct AppState {
    client: Arc<dyn ClientApi>,
}

impl AppState {
    /// 装配唯一的实现。
    #[must_use]
    pub fn new(client: Arc<dyn ClientApi>) -> Self {
        Self { client }
    }

    fn api(&self) -> &dyn ClientApi {
        self.client.as_ref()
    }
}

/// 角色、能力与版本。
#[tauri::command]
pub fn startup(state: State<'_, AppState>) -> Result<Startup, ClientApiError> {
    state.api().startup()
}

/// 会话列表。
#[tauri::command]
pub fn conversations(state: State<'_, AppState>) -> Result<Vec<ConversationView>, ClientApiError> {
    state.api().conversations()
}

/// 一个会话的消息。
#[tauri::command]
pub fn messages(
    state: State<'_, AppState>,
    conversation_id: String,
) -> Result<Vec<MessageView>, ClientApiError> {
    state.api().messages(&conversation_id)
}

/// 发一条消息。真实节点接线之前一定失败，失败原样返回给界面。
#[tauri::command]
pub fn send_message(
    state: State<'_, AppState>,
    conversation_id: String,
    body: String,
) -> Result<MessageView, ClientApiError> {
    state.api().send_message(&conversation_id, &body)
}

/// 保存一次换来的公钥。
#[tauri::command]
pub fn add_contact(
    state: State<'_, AppState>,
    mode: String,
    value: String,
) -> Result<ContactView, ClientApiError> {
    let mode = match mode.as_str() {
        "qr" => ExchangeMode::Qr,
        "short-code" => ExchangeMode::ShortCode,
        other => {
            return Err(ClientApiError::invalid_request(
                "addContact",
                format!("未知的交换方式 {other}，只接受 qr 与 short-code"),
            ));
        }
    };
    state.api().add_contact(mode, &value)
}

/// Coin 余额。
#[tauri::command]
pub fn coin_balance(state: State<'_, AppState>) -> Result<CoinBalance, ClientApiError> {
    state.api().coin_balance()
}
