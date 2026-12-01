//! Meshline 桌面外壳（规格「客户端技术栈」「统一二进制与角色配置」）。
//!
//! 这个 crate 只做三件事：开一个窗口装载 `ui/` 的构建产物、把角色配置文件读成界面能显示的角色、
//! 把 [`ClientApi`] 接进 Tauri 的命令层。它不是一个独立产品：真正收发的仍然是 `meshline-node`
//! 那一份产物，角色也只来自配置（C-ROLE-1、C-ROLE-2、C-ROLE-3）。
//!
//! 现在接进来的是唯一的内存替身实现 [`StandInClientApi`]：读路径给出一份明确标注的只读样本，
//! 写路径统一返回「节点未接线」。没有假加密，没有假网络，也没有假成功。

pub mod client;
pub mod commands;
pub mod role_config;

use std::sync::Arc;

use client::{ClientApi, StandInClientApi};
use commands::AppState;

/// 启动外壳。失败时向 stderr 写一行原因并以非零码退出，不 panic。
pub fn run() {
    let client: Arc<dyn ClientApi> = Arc::new(StandInClientApi::new());
    let result = tauri::Builder::default()
        .manage(AppState::new(client))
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
