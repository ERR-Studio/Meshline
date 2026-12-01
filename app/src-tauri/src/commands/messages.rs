// SPDX-License-Identifier: GPL-3.0-or-later
//! 消息命令：一个会话的一页历史、发一条、以所有者身份发布。
//!
//! 三个命令都是「把参数交给 ClientApi，把失败原样交回去」。发送失败时界面看到的是节点给的原文，
//! 不是一句「网络错误」。

use tauri::State;

use super::{AppState, off_thread};
use crate::client::api::ClientApiError;
use crate::client::types::{MessagePage, MessageView};

/// 一个会话的第一页历史。分页走 `messages_page`，这一条是给只需要第一页的地方用的。
#[tauri::command]
pub async fn messages(
    state: State<'_, AppState>,
    conversation_id: String,
) -> Result<Vec<MessageView>, ClientApiError> {
    let client = state.handle();
    off_thread(move || client.messages(&conversation_id)).await
}

/// 一个会话的一页历史。`after` 为空表示从头取。
#[tauri::command]
pub async fn messages_page(
    state: State<'_, AppState>,
    conversation_id: String,
    after: Option<u64>,
) -> Result<MessagePage, ClientApiError> {
    let client = state.handle();
    off_thread(move || client.messages_page(&conversation_id, after)).await
}

/// 发一条消息。私聊与群组走这里；Channel 没有订阅者的发送路径。
#[tauri::command]
pub async fn send_message(
    state: State<'_, AppState>,
    conversation_id: String,
    body: String,
) -> Result<MessageView, ClientApiError> {
    let client = state.handle();
    off_thread(move || client.send_message(&conversation_id, &body)).await
}

/// 以所有者身份在一个 Channel 上发布。
#[tauri::command]
pub async fn publish_message(
    state: State<'_, AppState>,
    conversation_id: String,
    body: String,
) -> Result<MessageView, ClientApiError> {
    let client = state.handle();
    off_thread(move || client.publish(&conversation_id, &body)).await
}
