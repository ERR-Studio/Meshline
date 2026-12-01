// SPDX-License-Identifier: GPL-3.0-or-later
//! 外壳启动：一个窗口、一个后端、一处选择点。
//!
//! 后端**只有一处**决定：`client()`。它装配 [`NodeClientApi`]——背后是一个真的
//! `meshline_node::Node`，按配置文件启动。替身实现只在测试里编译进来（`#[cfg(test)]`），发布
//! 产物里没有第二条路可以走，所以不存在「界面看起来正常、其实是样本」的配置。
//!
//! 窗口建好之后，节点推来的事件被接成两个 Tauri 事件（`meshline://message`、
//! `meshline://message-state`）：收到的消息因此不用刷新就出现在会话里。
//!
//! 外壳自己不碰加密、不碰网络、不做业务判断：那些都在节点里（C-ROLE-1、C-ROLE-2）。

pub mod client;
pub mod commands;
pub mod role_config;

use std::sync::Arc;

use client::node::UiEvent;
use client::{ClientApi, MessageGapEvent, MessageStateEvent, NodeClientApi};
use commands::AppState;
use tauri::Emitter;

/// 装配后端。整个外壳里唯一一次决定「数据从哪来」。
#[must_use]
pub fn client() -> Arc<NodeClientApi> {
    Arc::new(NodeClientApi::new())
}

/// 组装外壳。返回的是 Tauri 的构建器，测试可以在这里换一个后端。
fn builder(client: Arc<NodeClientApi>) -> tauri::Builder<tauri::Wry> {
    let forward = Arc::clone(&client);
    tauri::Builder::default()
        .setup(move |app| {
            let handle = app.handle().clone();
            forward.forward_to(move |event| deliver(&handle, event));
            Ok(())
        })
        .manage(AppState::new(Arc::clone(&client) as Arc<dyn ClientApi>))
        .invoke_handler(tauri::generate_handler![
            commands::startup,
            commands::unlock,
            commands::sessions::conversations,
            commands::messages::messages,
            commands::messages::messages_page,
            commands::messages::send_message,
            commands::messages::publish_message,
            commands::sessions::conversation,
            commands::sessions::create_group,
            commands::sessions::rename_group,
            commands::sessions::add_group_member,
            commands::sessions::remove_group_member,
            commands::sessions::create_channel,
            commands::sessions::subscribe_channel,
            commands::add_contact,
            commands::contact_card,
            commands::coin_balance,
        ])
}

/// 把一条节点事件推到界面。窗口已经关了就发不出去，这时什么都不做。
fn deliver(handle: &tauri::AppHandle, event: UiEvent) {
    let _ = match event {
        UiEvent::Message(message) => handle.emit("meshline://message", message),
        UiEvent::Gap { dropped } => handle.emit(
            "meshline://message-gap",
            MessageGapEvent {
                dropped: u64::try_from(dropped).unwrap_or(u64::MAX),
            },
        ),
        UiEvent::State {
            conversation_id,
            message_id,
            state,
        } => handle.emit(
            "meshline://message-state",
            MessageStateEvent {
                conversation_id,
                message_id,
                state,
            },
        ),
    };
}

/// 启动外壳。失败时向 stderr 写一行原因并以非零码退出，不 panic。
pub fn run() {
    if let Err(error) = builder(client()).run(tauri::generate_context!()) {
        eprintln!("meshline: 外壳启动失败：{error}");
        std::process::exit(1);
    }
}
