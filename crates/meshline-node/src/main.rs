//! 所有角色运行的唯一二进制（规格「统一二进制与角色配置」）。
//!
//! 角色由配置切换，编译产物只有这一个。配置文件格式尚未确定（规格 §9 第 12 项），所以当前
//! 启动时使用客户端角色，并把装配结果打印出来供装配代码自检。

use std::io::Write;

use meshline_node::{Capability, Node, Role, RoleConfig};

fn main() {
    let node = Node::assemble(RoleConfig::default());
    let config = node.config();

    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "meshline-node {}", env!("CARGO_PKG_VERSION"));
    let enabled = Role::ALL
        .iter()
        .filter(|role| config.has(**role))
        .map(|role| format!("{role:?}"))
        .collect::<Vec<_>>()
        .join(", ");
    let _ = writeln!(out, "roles: {enabled}");
    let _ = writeln!(
        out,
        "capabilities: {} (compiled in)",
        Capability::COMPILED_IN.len()
    );
    let kinds = node
        .channel_kinds()
        .iter()
        .map(|kind| format!("{kind:?}"))
        .collect::<Vec<_>>()
        .join(", ");
    let _ = writeln!(out, "channels: {kinds}");
    let _ = writeln!(out, "config file loading: pending spec §9 item 12 (ADR)");
}
