//! # meshline-node
//!
//! 角色配置与服务装配。对应规格「统一二进制与角色配置」与「8. 组件关系」：所有节点运行同一份
//! 编译产物，角色只决定启用哪些职责，不决定编译出哪一个二进制。
//!
//! 配置文件的格式与配置项写法尚未确定（规格 §9 第 12 项），因此本 crate 只固定内存中的角色
//! 形状与装配顺序，不解析任何文件格式。

pub mod node;
pub mod roles;

pub use node::Node;
pub use roles::{Capability, Role, RoleConfig};
