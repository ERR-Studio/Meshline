// SPDX-License-Identifier: GPL-3.0-or-later
//! 群组与 Channel 的命令：建群、增删成员、改群名、建频道、订阅、读会话详情。
//!
//! 授权全在节点里，这里不做判断：不是群主时节点拒绝，界面看到的就是那条拒绝。

use tauri::State;

use super::{AppState, off_thread};
use crate::client::api::ClientApiError;
use crate::client::types::{ConversationDetail, ConversationView};

/// 一个会话的细节：成员、所有者与标题。
#[tauri::command]
pub async fn conversation(
    state: State<'_, AppState>,
    conversation_id: String,
) -> Result<ConversationDetail, ClientApiError> {
    let client = state.handle();
    off_thread(move || client.conversation(&conversation_id)).await
}

/// 建一个群。
#[tauri::command]
pub async fn create_group(
    state: State<'_, AppState>,
    name: String,
    members: Vec<String>,
) -> Result<ConversationDetail, ClientApiError> {
    let client = state.handle();
    off_thread(move || client.create_group(&name, &members)).await
}

/// 改群名。只有群主的记录会被接受。
#[tauri::command]
pub async fn rename_group(
    state: State<'_, AppState>,
    conversation_id: String,
    name: String,
) -> Result<ConversationDetail, ClientApiError> {
    let client = state.handle();
    off_thread(move || client.rename_group(&conversation_id, &name)).await
}

/// 把一个身份加进群。
#[tauri::command]
pub async fn add_group_member(
    state: State<'_, AppState>,
    conversation_id: String,
    member: String,
) -> Result<ConversationDetail, ClientApiError> {
    let client = state.handle();
    off_thread(move || client.add_group_member(&conversation_id, &member)).await
}

/// 把一个身份移出群。
#[tauri::command]
pub async fn remove_group_member(
    state: State<'_, AppState>,
    conversation_id: String,
    member: String,
) -> Result<ConversationDetail, ClientApiError> {
    let client = state.handle();
    off_thread(move || client.remove_group_member(&conversation_id, &member)).await
}

/// 建一个 Channel。
#[tauri::command]
pub async fn create_channel(
    state: State<'_, AppState>,
    name: String,
    subscribers: Vec<String>,
) -> Result<ConversationDetail, ClientApiError> {
    let client = state.handle();
    off_thread(move || client.create_channel(&name, &subscribers)).await
}

/// 订阅一个 Channel：请求发给所有者，信封回来之后频道才出现在列表里。
#[tauri::command]
pub async fn subscribe_channel(
    state: State<'_, AppState>,
    owner: String,
    channel: String,
) -> Result<(), ClientApiError> {
    let client = state.handle();
    off_thread(move || client.subscribe_channel(&owner, &channel)).await
}

/// 会话列表。放在这里而不是 `mod.rs`：它与上面几个动作一起构成「三种会话」的完整入口。
#[tauri::command]
pub async fn conversations(
    state: State<'_, AppState>,
) -> Result<Vec<ConversationView>, ClientApiError> {
    let client = state.handle();
    off_thread(move || client.conversations()).await
}
