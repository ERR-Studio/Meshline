//! # meshline-transport
//!
//! 可插拔通道抽象。对应规格「传输层」：上层的消息逻辑与存储逻辑只依赖统一的通道接口，
//! 不绑定任何一种链路；互联网打洞、可选中继、蓝牙、Wi-Fi Direct、LoRa 都是这个 trait 下的
//! 实现。
//!
//! 本 crate 只定义接缝与一种内存通道（用于装配与测试），不含任何真实网络实现。具体链路的
//! 发现、切换与多通道并发策略尚未确定（规格 §9 第 3 项、第 11 项），由 ADR 定稿。

pub mod channel;
pub mod error;
pub mod loopback;

pub use channel::{Channel, ChannelKind, Inbound, Receipt};
pub use error::ChannelError;
pub use loopback::Loopback;
