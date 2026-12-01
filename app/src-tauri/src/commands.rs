//! Tauri 命令层：每个命令都是一次 [`ClientApi`] 调用，这里不做业务判断，也不吞错误。
//!
//! 命令是 `async` 的：节点的调用要跑在**它自己的**运行时上（`NodeHost` 持有那个运行时并
//! `block_on`），所以这里一律把工作丢给阻塞线程池，绝不在 Tauri 的异步上下文里嵌套运行时。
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

    /// 交给阻塞线程的一份句柄。
    fn handle(&self) -> Arc<dyn ClientApi> {
        Arc::clone(&self.client)
    }
}

/// 在阻塞线程池里跑一次同步的 ClientApi 调用。
async fn off_thread<T, F>(work: F) -> Result<T, ClientApiError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, ClientApiError> + Send + 'static,
{
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| ClientApiError::internal("shell", format!("后台任务没有完成：{error}")))?
}

/// 角色、能力、节点状态与版本。
#[tauri::command]
pub async fn startup(state: State<'_, AppState>) -> Result<Startup, ClientApiError> {
    let client = state.handle();
    off_thread(move || client.startup()).await
}

/// 会话列表。
#[tauri::command]
pub async fn conversations(
    state: State<'_, AppState>,
) -> Result<Vec<ConversationView>, ClientApiError> {
    let client = state.handle();
    off_thread(move || client.conversations()).await
}

/// 一个会话的消息。
#[tauri::command]
pub async fn messages(
    state: State<'_, AppState>,
    conversation_id: String,
) -> Result<Vec<MessageView>, ClientApiError> {
    let client = state.handle();
    off_thread(move || client.messages(&conversation_id)).await
}

/// 发一条消息。失败原样返回给界面。
#[tauri::command]
pub async fn send_message(
    state: State<'_, AppState>,
    conversation_id: String,
    body: String,
) -> Result<MessageView, ClientApiError> {
    let client = state.handle();
    off_thread(move || client.send_message(&conversation_id, &body)).await
}

/// 保存一次换来的公钥。
#[tauri::command]
pub async fn add_contact(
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
    let client = state.handle();
    off_thread(move || client.add_contact(mode, &value)).await
}

/// 本端的联系人卡片：界面显示它，对端粘贴它来加联系人。
#[tauri::command]
pub async fn contact_card(state: State<'_, AppState>) -> Result<String, ClientApiError> {
    let client = state.handle();
    off_thread(move || client.contact_card()).await
}

/// Coin 余额。链客户端接通之前返回 `stand-in`，并指名替身。
#[tauri::command]
pub async fn coin_balance(state: State<'_, AppState>) -> Result<CoinBalance, ClientApiError> {
    let client = state.handle();
    off_thread(move || client.coin_balance()).await
}
