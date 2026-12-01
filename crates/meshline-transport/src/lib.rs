// SPDX-License-Identifier: GPL-3.0-or-later
//! # meshline-transport
//!
//! 可插拔通道抽象。对应规格「传输层」：上层的消息逻辑与存储逻辑只依赖统一的通道接口，
//! 不绑定任何一种链路；互联网打洞、可选中继、蓝牙、Wi-Fi Direct、LoRa 都是这个 trait 下的
//! 实现。
//!
//! 三个部分：
//!
//! - [`Channel`] 与 [`Capability`]：接缝本身。实现方报告真实的 mtu、可靠性、成本与可用条件，
//!   上层据此分片与选址，从不 import 任何链路库的类型。
//! - [`frame`]：定界的帧编解码。只看长度、不看内容，所以中继与转发路径拿到的永远是原样字节。
//! - [`Router`]：按对端选路、同时保活多条通道、链路死亡时迁移在途帧。它不要求互联网通道存在。
//!
//! 本 crate 不含真实网络实现；`meshline-internet` 与 `meshline-local-link` 各提供一组实现。

pub mod address;
pub mod capability;
pub mod channel;
pub mod error;
pub mod frame;
pub mod loopback;
pub mod router;

pub use address::{Endpoint, PeerAddr};
pub use capability::{Availability, Capability, CostClass, Reliability};
pub use channel::{Channel, ChannelKind, Inbound, Receipt};
pub use error::ChannelError;
pub use loopback::Loopback;
pub use router::{Delivery, Migration, RoutePolicy, Router};
