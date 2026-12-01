//! 外壳启动：一个窗口、一个后端、一处选择点。
//!
//! 后端**只有一处**决定：`client()`。它现在装配 [`NodeClientApi`]——背后是一个真的
//! `meshline_node::Node`，按配置文件启动。替身实现只在测试里编译进来（`#[cfg(test)]`），发布
//! 产物里没有第二条路可以走，所以不存在「界面看起来正常、其实是样本」的配置。
//!
//! 外壳自己不碰加密、不碰网络、不做业务判断：那些都在节点里（C-ROLE-1、C-ROLE-2）。

pub mod client;
pub mod commands;
pub mod role_config;

use std::sync::Arc;

use client::{ClientApi, NodeClientApi};
use commands::AppState;

/// 装配后端。整个外壳里唯一一次决定「数据从哪来」。
#[must_use]
pub fn client() -> Arc<dyn ClientApi> {
    Arc::new(NodeClientApi::new())
}

/// 启动外壳。失败时向 stderr 写一行原因并以非零码退出，不 panic。
pub fn run() {
    let result = tauri::Builder::default()
        .manage(AppState::new(client()))
        .invoke_handler(tauri::generate_handler![
            commands::startup,
            commands::conversations,
            commands::messages,
            commands::send_message,
            commands::add_contact,
            commands::coin_balance,
        ])
        .run(tauri::generate_context!());

    if let Err(error) = result {
        eprintln!("meshline: 外壳启动失败：{error}");
        std::process::exit(1);
    }
}
