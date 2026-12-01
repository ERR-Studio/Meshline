// SPDX-License-Identifier: GPL-3.0-or-later
//! 桌面外壳的可执行入口。窗口、命令注册与角色读取都在 `lib.rs`。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    meshline_app::run();
}
