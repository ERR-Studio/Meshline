//! # meshline-local-link
//!
//! 蓝牙、Wi-Fi Direct、LoRa 等本地链路，与互联网通道实现同一个 [`meshline_transport::Channel`]。
//! 对应规格「传输层」：即便整个互联网基础设施不可用，设备之间仍须能直连通信，因此这些链路
//! 不以「能访问互联网」为前提。
//!
//! 链路发现、切换与多通道并发策略尚未确定（规格「传输层」末条实现约束），本 crate 因此只
//! 固定种类与接口，不猜测发现流程；真实的协议栈接入在 P3 进行。

pub mod link;

pub use link::{LinkKind, LocalLinkChannel};
