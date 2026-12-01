// SPDX-License-Identifier: GPL-3.0-or-later
//! 构建脚本：只让 Tauri 在编译期生成上下文，不做别的。
//!
//! 唯一的 `unwrap` 禁令例外不需要：这里没有可失败的输入。

fn main() {
    tauri_build::build()
}
